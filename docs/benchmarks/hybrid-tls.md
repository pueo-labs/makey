# Optional hybrid TLS for model benchmarks

With Python 3.15 and a compatible OpenSSL build, pass `--require-hybrid-tls` to
`scripts/run_agent_bench.py` with an HTTPS endpoint. Remote destinations still
require `--allow-remote-api` and separate authorization. Each request checks a
fresh, certificate-verified TLS 1.3 connection for a group defined in
[RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html) before sending HTTP
headers or task content. Unsupported runtimes and classical-only peers fail
closed. There is no automatic compatibility retry. Omitting this flag allows
the standard TLS defaults for HTTPS and local HTTP for loopback benchmarks.

This verifies key agreement up to the TLS terminator. It does not establish
post-quantum certificate authentication, origin forwarding protection, model
privacy or protection of stored records. The smoke test is entirely offline.
