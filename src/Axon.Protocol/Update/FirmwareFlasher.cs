using System.Security.Cryptography;

namespace Axon.Protocol.Update;

public sealed record FlashProgress(string Phase, int Done, int Total)
{
    public double Fraction => Total == 0 ? 0 : (double)Done / Total;
}

public sealed class FlashException : Exception
{
    /// <summary>True once the first erase command was acknowledged: the servo's old firmware is gone.</summary>
    public bool ServoMayBeUnbootable { get; }
    public FlashException(string message, bool unbootable = false, Exception? inner = null) : base(message, inner) =>
        ServoMayBeUnbootable = unbootable;
}

public sealed class FlashOptions
{
    /// <summary>Retransmissions of one frame whose ack is wrong, before giving up (the stock program also retries).</summary>
    public int MaxRetries { get; init; } = 3;
    public TimeSpan AckTimeout { get; init; } = TimeSpan.FromSeconds(2);
    /// <summary>Random source for challenge and filler. Tests replace it with a deterministic one.</summary>
    public Func<int, byte[]> Random { get; init; } = RandomNumberGenerator.GetBytes;
}

/// <summary>
/// Flashes an <see cref="SfmFile"/> through the programmer: enter update mode, exchange the challenge,
/// erase the pages, send every record, finish. Stops at the first reply that is not what the protocol
/// promises. The programmer, not the servo's own software, drives the servo into its bootloader, so
/// this also works on a servo whose firmware no longer answers.
/// </summary>
public static class FirmwareFlasher
{
    /// <summary>Phase 1 only: asks the bootloader who it is. Safe, nothing is erased or written.</summary>
    public static async Task<string> ProbeBootloaderAsync(IProgrammerLink link, FlashOptions? options = null, CancellationToken ct = default)
    {
        options ??= new FlashOptions();
        var enter = await link.ExchangeAsync(UpdateFrames.EnterFrame(), r => UpdateFrames.IsEnterReply(r), options.AckTimeout, ct);
        return UpdateFrames.BootloaderId(enter);
    }

    public static async Task FlashAsync(IProgrammerLink link, SfmFile image, FlashOptions? options = null,
        IProgress<FlashProgress>? progress = null, CancellationToken ct = default)
    {
        options ??= new FlashOptions();
        bool erased = false;
        int total = image.ErasePages.Count + image.Records.Count;
        int done = 0;
        try
        {
            // 0. free the signal wire (the stock program does this before every update)
            progress?.Report(new FlashProgress("Preparing", 0, total));
            await Exchange(link, UpdateFrames.PulseOffFrame(), r => UpdateFrames.IsPulseOffReply(r), options, ct,
                "The programmer did not answer the update preparation.");

            // 1. enter update mode and check the image is for this bootloader
            progress?.Report(new FlashProgress("Entering update mode", 0, total));
            var enter = await Exchange(link, UpdateFrames.EnterFrame(), r => UpdateFrames.IsEnterReply(r), options, ct,
                "The programmer did not answer the update request.");
            string bootId = UpdateFrames.BootloaderId(enter);
            if (!string.Equals(bootId, image.BootloaderId, StringComparison.OrdinalIgnoreCase))
                throw new FlashException($"This firmware is for bootloader {image.BootloaderId}, but the programmer reports " +
                                         $"{UpdateFrames.BootloaderVersion(enter)} / {bootId}. Nothing was changed.");

            // 2. challenge: the device's answer fixes the key for the whole session
            var challenge = options.Random(UpdateFrames.RegionLength);
            var reply = await Exchange(link, UpdateFrames.ChallengeFrame(challenge), r => UpdateFrames.IsChallengeReply(r, challenge), options, ct,
                "The programmer did not answer the key exchange.");
            var key = UpdateFrames.DeriveKey(challenge, reply);

            // 3. erase pages (from here on the old firmware is being destroyed)
            foreach (var page in image.ErasePages)
            {
                progress?.Report(new FlashProgress($"Erasing 0x{page:X4}", done, total));
                var frame = UpdateFrames.ErasePageFrame(page, key, options.Random);
                erased = true;   // from the moment an erase command is sent, the old firmware may already be gone
                await SendData(link, frame, UpdateFrames.EraseAck, options, ct, $"erase page 0x{page:X4}");
                done++;
            }

            // 4. data records, in file order
            foreach (var rec in image.Records)
            {
                if (done % 8 == 0) progress?.Report(new FlashProgress($"Writing 0x{rec.Address:X4}", done, total));
                var frame = UpdateFrames.RecordFrame(rec, key, options.Random);
                await SendData(link, frame, rec.Checksum, options, ct, $"record at 0x{rec.Address:X4}");
                done++;
            }

            // 5. finish
            progress?.Report(new FlashProgress("Finishing", done, total));
            await Exchange(link, UpdateFrames.FinishFrame(), r => UpdateFrames.IsFinishReply(r), options, ct,
                "The programmer did not confirm the end of the update.");
            progress?.Report(new FlashProgress("Done", total, total));
        }
        catch (FlashException ex) when (erased && !ex.ServoMayBeUnbootable)
        {
            throw new FlashException(ex.Message, unbootable: true, inner: ex);
        }
        catch (FlashException) when (!erased)
        {
            // Nothing was erased: leave update mode the way the stock program does (it sends the finish frame).
            await TryEndSessionAsync(link, options);
            throw;
        }
        catch (Exception ex) when (ex is TimeoutException or OperationCanceledException && erased)
        {
            throw new FlashException("The update was interrupted: " + ex.Message, unbootable: true, inner: ex);
        }
    }

    private static async Task TryEndSessionAsync(IProgrammerLink link, FlashOptions o)
    {
        try { await link.ExchangeAsync(UpdateFrames.FinishFrame(), r => UpdateFrames.IsFinishReply(r), o.AckTimeout); }
        catch { /* best effort */ }
    }

    /// <summary>
    /// Sends one data frame and requires the ack: byte 5 must equal <paramref name="expectedAck"/> (0x55 for
    /// erase, the record's checksum for data) and the rest of the frame must be echoed. Resends on a bad ack.
    /// </summary>
    private static async Task SendData(IProgrammerLink link, byte[] frame, byte expectedAck, FlashOptions o, CancellationToken ct, string what)
    {
        for (int attempt = 0; ; attempt++)
        {
            byte[] ack;
            try
            {
                ack = await link.ExchangeAsync(frame, r => UpdateFrames.IsDataAck(r, frame), o.AckTimeout, ct);
            }
            catch (TimeoutException) when (attempt < o.MaxRetries) { continue; }
            catch (TimeoutException ex) { throw new FlashException($"No ack for {what}.", inner: ex); }

            if (ack[5] == expectedAck && UpdateFrames.EchoesFrame(ack, frame)) return;
            if (attempt >= o.MaxRetries)
                throw new FlashException($"The device rejected {what} (ack 0x{ack[5]:X2}, expected 0x{expectedAck:X2}) after {attempt + 1} tries.");
        }
    }

    private static async Task<byte[]> Exchange(IProgrammerLink link, byte[] frame, Func<byte[], bool> isReply, FlashOptions o, CancellationToken ct, string timeoutMessage)
    {
        try { return await link.ExchangeAsync(frame, isReply, o.AckTimeout, ct); }
        catch (TimeoutException ex) { throw new FlashException(timeoutMessage, inner: ex); }
    }
}
