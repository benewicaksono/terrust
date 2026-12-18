# Security policy

Terrust stores connection details and talks to servers on your behalf, so we
take security reports seriously.

## Reporting a vulnerability

Please **don't open a public issue**. Use GitHub's private reporting instead:
**Security → Report a vulnerability** on this repository.

Include what you found, how to reproduce it, and what an attacker could do with
it. You'll get an acknowledgement within a week; we'll keep you posted while it
is fixed and credit you in the release notes unless you'd rather not be named.

## What is in scope

- Leaking saved passwords, key passphrases or private keys (to disk, logs,
  other processes, the network or other servers).
- Command injection: making Terrust run something on a server or this computer
  that the person didn't ask for (for example through a crafted file name,
  unit name, container name or server response).
- Bypassing host-key verification or the master-password lock.
- Weaknesses in the encrypted backup format.

## How secrets are handled

- Passwords and key passphrases live in the operating system's credential store
  (Windows Credential Manager, macOS Keychain, Secret Service on Linux), never in
  Terrust's JSON files.
- sudo passwords are sent on standard input, never as command-line arguments.
- The master password is stored only as a PBKDF2-HMAC-SHA256 hash (600,000
  iterations, random salt). It locks the interface and the commands that reveal
  connections; it does **not** encrypt the files in `%APPDATA%\terrust`.
- Backups are encrypted with AES-256-GCM using a key derived from the backup
  password with PBKDF2 (600,000 iterations, random salt and nonce per file).
