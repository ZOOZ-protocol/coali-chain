# coali-chain fuzz targets (PQ / ledger)

Isolated `cargo-fuzz` workspace — **does not** modify runtime or pallet crates.

## Targets

| Binary | What it exercises |
|--------|-------------------|
| `parse_tally` | `pallet_coali_ledger::parse_tally` / `parse_totals` (canonical JSON) |
| `user_proof_scale` | SCALE decode of `UserProof` (Classic/Hybrid) and `record_vote` / `record_trust` |
| `verify_ml_dsa_65` | Malformed ML-DSA-65 pk/sig sizes; ledger vs `pq-keys` agree |
| `register_pq_key` | `pallet_pq_keys::register_pq_key` with garbage BoundedVec payloads |
| `check_pq_signature` | `CheckPqSignature`: missing / truncated / replayed / wrong implication |

## Run

```bash
rustup toolchain install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run parse_tally -- -max_total_time=1800
```

`check_pq_signature` is heavy (ML-DSA sign + mock runtime). For ≥30 min campaigns prefer
`--sanitizer none` (or run the release binary directly) — AddressSanitizer + Substrate
`TestExternalities` churn can jetsam the process on macOS before `max_total_time`.

Artifacts land in `artifacts/<target>/`. Seed corpora live under `corpus/<target>/`.
Logs from long runs: `logs/` (gitignored).
