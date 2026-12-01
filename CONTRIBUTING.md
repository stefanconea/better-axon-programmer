# Contributing

Thanks for wanting to help. This is a robotics team project, so the process is simple but we do ask you to follow it.

## Branches

- `main` is what gets released. It should always build and pass its tests. Don't push to it directly.
- `staging` is where changes land first. Everything goes to `staging`, gets tested there, and only then is `staging` pushed to `main`.

So the order is always: your branch, then `staging`, then `main`.

## How to make a change

1. Fork the repo (or, if you're on the team, make a branch) starting from `staging`:
   ```
   git checkout staging
   git pull
   git checkout -b my-change
   ```
2. Make your change and commit it with a message that says what it does and why.
3. Open a pull request into `staging`, not `main`.
4. Once it's merged and `staging` looks good (CI green, and tested on a servo if the change touches the protocol, settings or flashing), a maintainer merges `staging` into `main`. Releases are tagged from `main`.

Hotfixes follow the same path. If something on `main` is badly broken, fix it in `staging` first and then bring it across.

## Before you open a pull request

- `cargo test --workspace` passes. CI runs it on Windows, Linux and macOS, and builds the Android app, so a red CI means it isn't ready.
- If you changed anything that talks to a servo, say what hardware you tried it on (model, firmware version, which programmer). If you couldn't test it on hardware, say that too. We'd rather know.
- Anything that writes to a servo or flashes firmware has to be safe by default: ask for confirmation, only write what the user changed, and never touch the bootloader. Read the safety notes in `docs/app.md` before you touch that code.
- New protocol behaviour needs a test that replays a recorded frame or runs against the simulator in `axon-core`. Put real captures in `docs/captures/` and describe them in `docs/hid-protocol.md`.
- Keep the code clean and mostly uncommented. Name things well instead. Where something is genuinely surprising (a hardware quirk, a number from a capture), a short comment is fine.
- Keep pull requests small and about one thing.

## What not to commit

- Secrets, license files or anything tied to your machine.
- Build output (`target/`, `android/build/`, `dist/`).
- Firmware you didn't dump yourself or aren't allowed to share.

## Reporting a bug

Open an issue and tell us what you did, what you expected, what happened, the servo model and firmware, the programmer, and your OS. The log panel at the bottom of the app is the most useful thing to paste in.

## Licence

By contributing you agree that your work is licensed under the same terms as the project (MIT or Apache-2.0).
