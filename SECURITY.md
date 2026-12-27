# Security policy

## Supported versions

Only the latest 1.x release receives fixes.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: the "Report a vulnerability" button in the Security tab. Do not open a public issue.

## Known limits

- The navigation guard resolves host names, but a name that changes its address between the check and the request can slip through, and subresources are not filtered.
- The main port is meant to be bound to `127.0.0.1` or reached through an SSH tunnel, never exposed to the internet.
- The optional remote help viewer may be published behind TLS. Its protection is a code that works once, five attempts per request, and a door that is otherwise closed. The limit counts attempts, not addresses, so a stranger who knows the URL can use them up while the door is open. The code travels inside the link sent in the chat: whoever opens it first gets in. Without a PIN, opening the link signs in, so a scanner that runs the page's JavaScript could spend it. A compromised agent knows the code too; its browser is refused the published address, but an agent with a shell could still sign in with it, and input sent through the viewer is not subject to the approval gate. Treat the gate as a speed bump, not a wall. With `DOGHOT_VIEWER_APPROVE_WITHOUT_PIN=1` the owner gives up even that: whoever holds the link, the agent included, can approve.
- An agent that can read the vault key on disk can decrypt the vault; do not store banking or primary e-mail passwords.
