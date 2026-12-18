# Contributing to Terrust

Thanks for helping. This guide covers how to report problems, propose changes
and get a pull request merged.

## Reporting a bug or asking for a feature

- Search the existing issues first.
- Use the **Bug report** or **Feature request** template. For bugs, include the
  Terrust version, your OS, what the server runs (e.g. Ubuntu 22.04,
  OpenSSH 8.9), the steps, and what you expected.
- **Never paste passwords, private keys, host names or IP addresses you don't
  want public.** Replace them with placeholders.
- Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## Setting up

You need Rust (stable), Node.js 20+ and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev
```

[AGENTS.md](AGENTS.md) explains the architecture, conventions and a few traps —
please read it before a larger change. It also shows how to start a throwaway
SSH server in Docker for testing.

## Making a change

1. Open an issue first for anything bigger than a small fix, so we can agree on
   the approach.
2. Create a branch from `main`.
3. Keep the change focused; unrelated clean-ups go in their own PR.
4. Before pushing:
   ```sh
   npm run check                      # 0 errors, 0 warnings
   cd src-tauri && cargo fmt && cargo clippy
   ```
5. Test it against a real server, including the unhappy paths: wrong password,
   dropped connection, a file name with spaces or quotes, a server without sudo.
6. Open the pull request using the template and describe how you tested it.
   Screenshots or a short recording help for anything visible.

## Code guidelines (the short version)

- Quote anything that goes into a shell command (`shell_quote` in Rust, `shq`
  in TypeScript). Never put secrets on a command line or in an error message.
- Don't hold a `parking_lot` lock across `.await`.
- Svelte 5 runes; clean up timers and streams when a view unmounts.
- Plain, sentence-case interface text; destructive actions ask first.
- Both dark and light appearance must look right.

## Commit messages

Use the imperative mood and say what changes for the person using Terrust,
e.g. `Keep file modification times when uploading`. Reference issues with
`Fixes #123` where it applies.

## License

By contributing you agree that your contributions are licensed under the
[MIT License](LICENSE).
