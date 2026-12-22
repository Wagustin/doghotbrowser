# Chromium sandbox in the image

The `Runtime image test` workflow compares these combinations on Ubuntu 24.04
without changing sysctls. `OK` means `/healthz` answered 200 and Chromium stayed
alive. The results for each commit are published in the
`image-test-results/security-results.json` artifact together with the logs of
every container.

| Seccomp | AppArmor confined | AppArmor unconfined |
| --- | --- | --- |
| Docker default | Fails | Fails |
| doghot profile (`docker/seccomp-doghot.json`) | **OK** | Fails |
| unconfined | **OK** | Fails |

Run `50780673458` (commit `58db467`, 2026-12-21) passed this matrix. Every
failure shows the same Chromium error: the zygote cannot create the sandbox
namespaces (`No usable sandbox!`) and the CDP handshake breaks.

There are two independent blockers:

- **Unconfined AppArmor always fails**, with any seccomp profile: the host
  kernel restricts unprivileged user namespaces for processes that AppArmor does
  not confine, and the `docker-default` profile is what grants them. That is why
  both passing combinations are confined.
- **Docker's default seccomp profile** blocks the namespace clones the zygote
  needs, and fails even with AppArmor confinement.

The custom profile starts from the default profile published by Moby
(`defaultAction: SCMP_ACT_ERRNO`, 60 entries, 427 unique syscall names) and adds
one `SCMP_ACT_ALLOW` rule for `clone`, `clone3`, `unshare`, `setns`, `chroot` and
`pivot_root`. Seccomp cannot safely inspect the structure that the `clone3`
argument points to, so that syscall is allowed without filtering flags. With the
custom profile and AppArmor confinement, Chromium starts with its own sandbox:
it is the least permissive combination that passes, and the matrix order in
`image-test.yml` picks it for the smoke test.

Smoke test of that run (`image-test-results` artifact): `/healthz` answered 200
in 1.04 s; MCP listed 3 tools (Code Mode is the default); `view_ok` was `true`
with 6 elements; there were no root processes and no `--no-sandbox` flag;
Chromium and Xvnc were alive; the profile wrote 116 files; memory was 130.3 MiB
idle and 130.3 MiB after navigating (of 15.61 GiB); the image measured
876,716,423 bytes; and the restart check passed (`restart_ok`).

The RAM budget (`bench/budget.toml`, `ram-results.json` artifact) also passed:
156.7 MB active, 153.9 MB in light rest, 12.3 MB in deep rest with hibernation,
wake in 1020.2 ms and 118.1 MB after waking. No budget failures.

To repeat: run `workflow_dispatch` on `Runtime image test` for the branch you
want. The `image-test-results` artifact holds the JSON files, the logs for each
combination and a copy of the seccomp profile used.
