# Security policy

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: the "Report a vulnerability" button in the Security tab. Do not open a public issue.

## Known limits

- The navigation guard does not resolve hostnames, so a name that points at a private address is not blocked.
- The service is meant to be bound to `127.0.0.1` or reached through an SSH tunnel, not exposed to the internet.
- An agent that can read the vault key on disk can decrypt the vault; do not store banking or primary e-mail passwords.
