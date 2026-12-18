## What this changes

<!-- One or two sentences, from the point of view of someone using Terrust. -->

Fixes #

## How I tested it

<!-- Which server/OS, which steps, including unhappy paths (wrong password,
     dropped connection, names with spaces or quotes, no sudo, …). -->

## Screenshots

<!-- For anything visible. Check both dark and light appearance.
     Blur host names, IP addresses and user names you don't want public. -->

## Checklist

- [ ] `npm run check` reports 0 errors and 0 warnings
- [ ] `cargo clippy` (in `src-tauri/`) adds no warnings, and the code is `cargo fmt`-ed
- [ ] Anything put into a shell command is quoted (`shell_quote` / `shq`)
- [ ] No passwords, keys or other secrets end up on a command line, in logs or in errors
- [ ] Destructive actions ask for confirmation
- [ ] README / AGENTS.md updated if behaviour, shortcuts or architecture changed
