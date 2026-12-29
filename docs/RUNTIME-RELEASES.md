# Runtime releases

Every runtime deployed on the testnet is built with [srtool](https://github.com/paritytech/srtool)
(reproducible builds) by the CI job "Reproducible runtime (srtool)" on a `runtime-*` tag, and
published as a GitHub release with its hashes. The file deployed is that release file; the chain's
`:code` storage must hash to the same value.

Storage migrations so far run in the upgrade block (single-block). That is fine at testnet size;
before mainnet, any migration that walks a large map (trusts, votes) must be multi-block
(`pallet-migrations`), so that an upgrade can never exceed a block's weight.

## 217 — not deployed

srtool wasm only. Live testnet is still **213**. No live `setCode`.

| | |
|---|---|
| File | `coali_runtime.compact.compressed.wasm`, 873 106 bytes |
| blake2-256 | `0xb1cfc8406d43dde884606cee14bec29445ce5b4f95823bff04e8cc99bc19145c` |
| Proposal hash (`system.setCode`) | `0x5f25641b64f220a33acbb040468678141a3da4bb8e3bfc51c352fd9ffb2ea2ee` |
| spec / transaction version | 217 / 4 |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime`, image `paritytech/srtool:1.93.0` |
| Source | branch `srtool-217`, commit `c1365fb` |
| CI | [run 52473533620](https://github.com/ZOOZ-protocol/coali-chain/actions/runs/52473533620) |
| Local copy | `wasm-archive/217-srtool-coali_runtime.compact.compressed.wasm` (gitignored) |
| Changes | Identity pallet: KYC on a sub-address, no person code, no person country. One active KYC per app. Uncertified KYC stops at 8 of 16 slots. Suspended-app KYC reads as uncertified and frees its slot. `register_app` holds a caution that stays while the app exists, including after certification. The deposit is refunded only on `close_app` if the app is not suspended, and kept if the app is suspended. Starting amount 100 ZOOZ; the foundation can change it with `set_app_deposit` for later registrations. A certified app that binds a different attester loses `identity_attester_approved` until a new foundation approval. `set_app_attester` needs the attester consent signature. `attestation_id` never restarts, even after `erase_kyc`. Certified tickets v2 carry genesis hash, nonce and a 24 h cap. Vote tickets carry `counts_as_national`. Certified vote and trust are billed like the matching uncertified call. Two exclusive counts. Catalog seeded after the upgrade in sudo batches. Identity calls charge 3× the measured CPU, same rule as the ledger. `attest_kyc` CPU is 744 µs (auditor worst 248 µs × 3). `purge_suspended_kyc` CPU is 498 µs (auditor worst 166 µs × 3). `record_certified_trust` stays 589 µs CPU, charged at 1 767 µs after the ledger × 3, above the auditor worst 734 µs. |

The 29 Dec first srtool wasm `0xf0968515…e2fbf6e` (873 143 bytes), the 27 Dec local hashes `0xfa4b4f5e…045f7d` (855 110 bytes), `0x49eb6faa…003832` (829 510 bytes) and `0x2c0cd4a4…33e6ac` (848 733 bytes), the 25 Dec local wasm (`0x70cb87f6…5625bd`, 827 480 bytes), and the earlier `0x6dbe3426…c5ddc3` (818 092 bytes) are obsolete. The hash above was rehearsed on a fresh fork of live block 1,090,975. Do not `setCode` any other file.

`seed_catalog_batch` walks at most `limit` catalog entries from `CatalogSeedCursor`.

## 213 — live since 2026-12-06 (block #762008)

| | |
|---|---|
| Source commit | `50ef44b` (`Bill post-quantum bytes at a reduced rate.`) |
| File | on-chain `:code`, 749 317 bytes |
| blake2-256 | `0xa8a4ebf3c27fad20079f1c22a70f5c0a771c99607d3576140c73706654061b3b` |
| spec / transaction version | 213 / 4 |
| Changes | ML-DSA bytes billed at a reduced rate; every other byte stays at the full per-byte rate. No GitHub `runtime-213` tag is published in this repository. |

`setCode` in block [#762008](https://explorer.testnet.zooz.network/tx/762008-1). After the upgrade: `:code` hashes to the value above, spec 213, transaction version 4. Rechecked 29 Dec 2026: live head still spec 213, same `:code` hash.

## 211 — 2026-12-06 (block #760763, replaced at #762008)

| | |
|---|---|
| Release | [`runtime-211-rc2`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-211-rc2) (commit `dcee66e`) |
| File | `coali_runtime.compact.compressed.wasm`, 752 719 bytes |
| blake2-256 | `0x29911d36fe6e1ebd63298eb3b82d06726b0f2a11383e176b5f8cb9c6994cd7b1` |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 211 / 4 |
| Changes | Post-quantum keys (`pallet-pq-keys`, `CheckPqSignature` before `CheckWeight` and `ChargeTransactionPayment`). Hybrid vote and trust proofs (v2) stay optional: `AttesterPqRequired` and `HybridRequired` default to off. `BlockLength` max is 2 MiB (a hybrid vote is about 5.5 KB). ChainTag for this testnet is `coali-01`; mainnet must use a different tag. |

`setCode` via `scripts/e2e/set-code.mjs` in block [#760763](https://explorer.testnet.zooz.network/tx/760763-1). After the upgrade: `:code` hashes to the value above, spec 211, transaction version 4, blocks and finality continue. `AttesterPqRequired` and `HybridRequired` were not enabled.

## 209 — 2026-11-01 to 2026-12-06 (block #251407, replaced at #760763)

| | |
|---|---|
| Release | [`runtime-209-rc1`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-209-rc1) (commit `f357ff4`) |
| File | `coali_runtime.compact.compressed.wasm`, 731 368 bytes |
| blake2-256 | `0x483c54f9972562443e964303bb02d562a1aaadf73c9e49e78ff5a51b4c02ba23` |
| Proposal hash (`system.setCode`) | `0x44b26e48d854b56315ed7c5ff837d817ae8af18afea254565d47527c79edabda` |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 209 / 2 |
| Changes | `recordVote`, `revealVotes` and `publishSnapshot` are `DispatchClass::Operational`, so they keep the 25% of the block that transfers cannot fill. `recordTrust` stays normal, with at most 15% of the normal-class weight per block, 32 calls per attester per block, and one change per edge (truster, trusted, category) per hour (`QuotaExceeded`, `TooSoon`). No migration: the new counters start empty. |

Rehearsed on a local chain started from the 208 release file with `scripts/e2e/rehearse-209.mjs` (release wasm); applied with `scripts/e2e/set-code.mjs`. The relayer waits for the hour instead of sending a refused trust change. On the testnet after the upgrade: `:code` hashes to the value above, blocks and finality continue, 4 validators, the relayer picked up spec 209 without a restart, `relayer/reconcile.mjs` reports 5 mismatches, all queued votes of one user that are no longer official votes in the app.

## 208 — live since 2026-10-20 (block #87180)

| | |
|---|---|
| Release | [`runtime-208-rc3`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-208-rc3) (commit `fd1b305`) |
| File | `coali_runtime.compact.compressed.wasm`, 730 766 bytes |
| blake2-256 | `0x28213dd77faebefc7da27ef42b61763fd0e78014929c1e128072b2c701f7b919` |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 208 / 2 |
| Changes | `recordTrust` refuses a category that is not in the registry (`UnknownCategory`); edges recorded before 208 can still be revoked. `proofOfTrust.heartbeat` is accepted only from a validator or candidate that has registered session keys (`NoSessionKeys`). The category registry is seeded at genesis. |

Rehearsed on a local 207 chain with `scripts/e2e/rehearse-208.mjs` (CI wasm). On the testnet after the upgrade: `:code` hashes to the value above, 36 categories, the 8 trusts still counted in their domains (1, 2, 9, 16, 19), 4 validators, `relayer/reconcile.mjs` reports everything matches.

## 207 — live since 2026-10-20 (block #84687)

| | |
|---|---|
| Release | [`runtime-207-rc1`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-207-rc1) (commit `a2204e2`) |
| File | `coali_runtime.compact.compressed.wasm`, 730 990 bytes |
| blake2-256 | `0x2c7c12e8893ec48d3d834dd5bc50d55cd938c4040f5ee429d9274e1abae09439` |
| Proposal hash (`system.setCode`) | `0xa01233f30819fb297d885d3d34f7bb3017db6155dcc0f1e4c68a4ab0f4cd2b0e` |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 207 / 2 |
| Changes | Category registry (`coaliLedger.categories`, `setCategory`; `docs/CATEGORIES.md`): domains counted across apps (`trustReceivedIn`), positions per app (`trustReceivedFor`); ledger storage v2 migration counts the existing trusts. Seat rotation only from 32 available validators (`RotationMinValidators`); a newcomer takes a rotating seat only if it authored a block, came back online or sent `proofOfTrust.heartbeat` within a day (`RecentlySeen`). |

Rehearsed on a local 206 chain with `scripts/e2e/rehearse-207.mjs` (CI wasm). On the testnet after the upgrade: `:code` hashes to the value above, 36 categories (12 positions), the 8 trusts counted in their domains, `relayer/reconcile.mjs` reports everything matches, per category included.

## 206 — live since 2026-10-20 (block #78949)

| | |
|---|---|
| Release | [`runtime-206-rc2`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-206-rc2) (commit `35e09a5`) |
| File | `coali_runtime.compact.compressed.wasm`, 729 627 bytes |
| blake2-256 | `0xdc09427118f189fa1239b6f45291f997ebe0022073b21ecce0dcc804c9401b1b` |
| Proposal hash (`system.setCode`) | `0xaa0ddb287b649c2ab83f8c85581282f6784585f4fc9b55d0e762b3712a00b5a8` |
| Build | srtool (CI job "Reproducible runtime (srtool)"), package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 206 / 2 |
| Changes | Block reward pegged to the dollar: each active validator earns `validatorRewardMicroUsd` ($6) a month at the oracle price, capped by the halved `blockReward`. Optional seat rotation in proof of trust (`setRotation`), off by default. |

Rehearsed on a local 205 chain with `scripts/e2e/rehearse-206.mjs`; on the testnet, the Fuel pays 225 012 planck per block with 4 validators.

## 205 — live since 2026-10-19 (block #62596)

| | |
|---|---|
| Release | [`runtime-205-rc2`](https://github.com/ZOOZ-protocol/coali-chain/releases/tag/runtime-205-rc2) (commit `5bc9a6d`) |
| File | `coali_runtime.compact.compressed.wasm`, 714 700 bytes (3 625 276 decompressed) |
| blake2-256 | `0x9b045e529b44cee00cc5edf0321d44db8a5034a6242a2ed1773be7bf8842035f` |
| Proposal hash (`system.setCode`) | `0x8541f5e3004c96cbd5dbe28f65f2ff52e18331a4deee5ae2246f74363b6368e5` |
| IPFS (CIDv0) | `QmSPjG85ijTzaGYs7iNy9JfHELmxYgG6bLDmVSDnB5bHwC` |
| Build | srtool v0.18.4, rustc 1.93.0, package `coali-runtime`, runtime dir `runtime` |
| spec / transaction version | 205 / 2 |

### Reproduce the build

With Docker, from a clone of this repository:

```sh
git checkout runtime-205-rc2
docker run --rm -it \
  -e PACKAGE=coali-runtime -e RUNTIME_DIR=runtime \
  -v "$PWD":/build \
  paritytech/srtool:1.93.0 build --app --json
```

The `blake2_256` of `runtimes.compressed` in the JSON output must equal the hash above. Or let
GitHub rebuild it: run the CI workflow by hand (`workflow_dispatch`) and compare the hashes of the
"Reproducible runtime (srtool)" job.

### Check what runs on chain

```sh
node -e '
const { ApiPromise, WsProvider } = require("@polkadot/api");
const { blake2AsHex } = require("@polkadot/util-crypto");
ApiPromise.create({ provider: new WsProvider("wss://rpc.testnet.zooz.network") }).then(async (api) => {
  console.log(blake2AsHex((await api.rpc.state.getStorage(":code")).unwrap(), 256));
  process.exit(0);
});'
```

Prints the blake2-256 of the runtime in use; for 206 it is the hash above.

## Earlier runtimes

203 and 204 were built locally (not reproducible); 204 went live on 2026-10-18 (block #57046).

