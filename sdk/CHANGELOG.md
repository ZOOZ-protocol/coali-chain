# Changelog

## 0.5.1

- **Wallet durable PQ key:** `createPqRegistration` / `getPqKey` / `walletPqUri` — derive
  `…//coali//pq//wallet` (Israel 3 `normalizeWords`), build `pqKeys.registerPqKey` args
  (first registration only). After register, transfers use `signWithOptionalPq`.
- `registerPayload` helper aligned with runtime 211 / relayer.

## 0.5.0

- **Post-quantum (runtime 211):** ML-DSA-65 helpers (`mldsaSeedFromUri`, keygen/sign/verify) matching `docs/pq/MLDSA-SEED.md`.
- Hybrid vote/trust UserProof builders (`createHybridVoteProof`, `createHybridTrustProof`) and verifiers (`verifyVoteProof`, `verifyTrustProof`) that accept Classic (v1) and Hybrid (v2) and report which.
- CheckPqSignature support for extrinsic signing (`CHECK_PQ_SIGNED_EXTENSIONS`, `signWithOptionalPq`); `connect()` registers the 211 extensions.
- Existing `ExplorerClient.verifyVote` (commitment check) is unchanged.

## 0.4.0

- Previous release (tokens, explorer client, wallet helpers).
