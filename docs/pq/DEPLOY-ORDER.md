# PQ durable keys — deploy order

Do **not** register attester PQ keys until the relayer can attach an ML-DSA-65
signature on every extrinsic for those accounts.

## Order

1. **Runtime upgrade** — ship `pallet-pq-keys` + `CheckPqSignature` in `TxExtension`
   (`AttesterPqRequired` stays `false`). Accounts without a registered key behave
   as before (`CheckPqSignature = None`).
2. **Relayer / SDK** — build and deploy a relayer that:
   - reads `AccountPqKeys` for the signing account;
   - if a key is present, signs
     `blake2_256(SCALE(ChainTag ‖ inherited_implication))` with ML-DSA-65 and
     puts the signature in `CheckPqSignature`;
   - if absent, leaves `CheckPqSignature = None`.
3. **Only then** — each attester (ledger + identity) calls `register_pq_key`.
   After that, every extrinsic from that account must carry a valid ML-DSA sig.
4. **Optional later** — root sets `set_attester_pq_required(true)` so ledger and
   identity attesters cannot operate without a registered PQ key.

## Lost key

There is no `unregister`. Rotation needs the old ML-DSA key. If it is lost, root
calls `force_reset_pq_key(account)` (emits `PqKeyForceReset`), then the account
may `register_pq_key` again.

## Batch

`utility.batch` / `batch_all` is one extrinsic → one inherited implication → one
ML-DSA signature covers the whole batch.

## Relayer

- Ephemeral vote/trust ML-DSA: [`MLDSA-SEED.md`](./MLDSA-SEED.md)
- Attester seeds: `ATTESTER_MLDSA_SEED`, `TRUST_ATTESTER_MLDSA_SEED`,
  `IDENTITY_ATTESTER_MLDSA_SEED`, `KYC3_ATTESTER_MLDSA_SEED` (32-byte hex).
  Generate with `node relayer/generate-mldsa-seeds.mjs` → `deploy/secrets/` (gitignored).
- Register after deploy: `node --env-file=… relayer/register-pq-keys.mjs`
- Local e2e (no outbox): `scripts/e2e/pq-local.mjs` against `scripts/local-net.sh`

## Replay protection (`ChainTag`)

Every PQ-signed payload binds an 8-byte `ChainTag` (runtime const, testnet =
`coali-01`):

| Payload | Tag location |
|---|---|
| `coali/vote/v2` | SCALE field after context |
| `coali/trust/v2` | SCALE field after context |
| `coali/pq-register/v1` | SCALE field after context |
| `CheckPqSignature` | `blake2_256(SCALE(ChainTag ‖ inherited_implication))`; the implication also includes `CheckGenesis` (genesis hash), era, nonce, … |

A signature from another chain (wrong tag or wrong genesis) fails verify.

**Mainnet MUST use a different `ChainTag` than the testnet** (and a different
genesis). Reusing `coali-01` on mainnet would let a testnet PQ signature verify
against the same account payload shape if genesis were ever shared or forked
carelessly. Change `CoaliChainTag` in `runtime/src/configs/mod.rs` before any
mainnet genesis build.
