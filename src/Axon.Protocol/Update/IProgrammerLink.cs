namespace Axon.Protocol.Update;

/// <summary>Raw frame exchange with the programmer: send one 64-byte frame, wait for its reply.</summary>
public interface IProgrammerLink
{
    /// <summary>
    /// Sends <paramref name="frame"/> and returns the first reply for which <paramref name="isReply"/> is true.
    /// Throws <see cref="TimeoutException"/> if none arrives within <paramref name="timeout"/>.
    /// </summary>
    Task<byte[]> ExchangeAsync(byte[] frame, Func<byte[], bool> isReply, TimeSpan timeout, CancellationToken ct = default);
}
