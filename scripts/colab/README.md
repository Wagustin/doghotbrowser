# Colab benchmark

From a Colab VM with `colabx` installed, run:

```sh
GH_TOKEN=... colabx run --timeout 900 scripts/colab/bench.py
```

Alternatively, set `DOGHOT_SRC_URL` to a tar.gz source archive and omit
`GH_TOKEN`. The script installs Xvfb, TigerVNC, Google Chrome Stable and
minimal Rust, builds `doghotd`, then saves measurements to
`/content/bench-out.json` and prints the same JSON between `RESULT_BEGIN` and
`RESULT_END`. The token is used only in the in-memory request header and is
never printed or saved.

Estimated runtime: 5–12 minutes, mostly apt installation and a release build.
Estimated peak memory: 2–4 GiB; CPU-only Colab is sufficient. These are
estimates, not measurements.
