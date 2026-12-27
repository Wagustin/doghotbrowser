# Security policy

## Supported versions

Only the latest 1.x release receives fixes.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: the "Report a vulnerability" button in the Security tab. Do not open a public issue.

## Known limits

- The navigation guard resolves host names, but a name that changes its address between the check and the request can slip through, and subresources are not filtered.
- The main port is meant to be bound to `127.0.0.1` or reached through an SSH tunnel, never exposed to the internet.
- The optional remote help viewer may be published behind TLS. Its protection is a code that works once, five attempts per request, and a door that is otherwise closed. The limit counts attempts, not addresses, so a stranger who knows the URL can use them up while the door is open. The code is sent in the chat: whoever reads it first can use it. A compromised agent knows the code too; its browser is refused the published address, but an agent with a shell could still sign in with it, and input sent through the viewer is not subject to the approval gate. Treat the gate as a speed bump, not a wall.
- With a security key registered, the code alone no longer opens the viewer; it takes a key, or a code together with the PIN. Keys can only be made from a session opened with the PIN, so whoever learns the PIN and a live code, for example through a fake page, can add a lasting key. The data volume holds the public keys: an agent that can write there, or use Docker, can put its own.
- An agent that can read the vault key on disk can decrypt the vault; do not store banking or primary e-mail passwords.
