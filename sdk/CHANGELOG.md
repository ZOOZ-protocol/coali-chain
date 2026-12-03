# Changelog

## 0.5.0

- **Post-quantum (runtime 211):** ML-DSA-65 helpers (`mldsaSeedFromUri`, keygen/sign/verify) matching `docs/pq/MLDSA-SEED.md`.
- Hybrid vote/trust UserProof builders (`createHybridVoteProof`, `createHybridTrustProof`) and verifiers (`verifyVoteProof`, `verifyTrustProof`) that accept Classic (v1) and Hybrid (v2) and report which.
- CheckPqSignature support for extrinsic signing (`CHECK_PQ_SIGNED_EXTENSIONS`, `signWithOptionalPq`); `connect()` registers the 211 extensions.
- Existing `ExplorerClient.verifyVote` (commitment check) is unchanged.

## 0.4.0

- Previous release (tokens, explorer client, wallet helpers).
