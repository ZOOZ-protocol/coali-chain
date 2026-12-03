// Offline PQ tests: seed derivation + hybrid proofs match docs/pq vectors / relayer.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { stringToU8a, u8aToHex, hexToU8a } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import { Keyring } from "@polkadot/keyring";
import {
  mldsaSeedFromUri,
  mldsaKeypairFromSeed,
  mldsaSign,
  mldsaVerify,
  ML_DSA_65_PK_LEN,
  ML_DSA_65_SIG_LEN,
  createHybridVoteProof,
  createHybridTrustProof,
  verifyVoteProof,
  verifyTrustProof,
  userProofClassic,
  votePayloadV1,
  voteCommitment,
  pqExtensionMessage,
  assertCallChangesBreakPq,
} from "../dist/index.js";

await cryptoWaitReady();

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const vec = JSON.parse(readFileSync(join(root, "docs/pq/test-vectors.json"), "utf8"));

test("mldsa seed derivation matches docs/pq/test-vectors.json", () => {
  const seed = mldsaSeedFromUri(vec.uri);
  assert.equal(u8aToHex(seed), vec.seed32);
});

test("noble signs and verifies the fixed cross-vector (deterministic)", () => {
  const { publicKey, secretKey } = mldsaKeypairFromSeed(hexToU8a(vec.seed32));
  assert.equal(publicKey.length, ML_DSA_65_PK_LEN);
  const msg = hexToU8a(vec.message);
  const sig = mldsaSign(msg, secretKey, { deterministic: true });
  assert.equal(sig.length, ML_DSA_65_SIG_LEN);
  assert.equal(mldsaVerify(sig, msg, publicKey), true);
  const pkFile = readFileSync(join(root, "docs/pq/test-vector-pk.hex"), "utf8").trim();
  const sigFile = readFileSync(join(root, "docs/pq/test-vector-sig.hex"), "utf8").trim();
  assert.equal(u8aToHex(publicKey), pkFile.startsWith("0x") ? pkFile : `0x${pkFile}`);
  assert.equal(u8aToHex(sig), sigFile.startsWith("0x") ? sigFile : `0x${sigFile}`);
});

test("createHybridVoteProof verifies as Hybrid; classic still verifies as Classic", () => {
  const decision = "11111111-2222-4333-8444-555555555555";
  // Soft-path URIs (dev "//Alice") — same code path as full mnemonics in the app/relayer.
  const uri = `//Alice//coali//u//sdk-test//vote//${decision}`;
  const commitment = hexToU8a(voteCommitment(decision, "yes", "aa".repeat(32)));
  const hybrid = createHybridVoteProof({ uri, decision, commitment, kind: "Direct" });
  const v = verifyVoteProof({
    proof: hybrid.proof,
    decision,
    voterPublicKey: hybrid.publicKey,
    commitment,
    kind: "Direct",
  });
  assert.equal(v.ok, true);
  assert.equal(v.kind, "Hybrid");

  const pair = new Keyring({ type: "sr25519", ss58Format: 42 }).addFromUri(uri);
  const payload = votePayloadV1(decision, pair.publicKey, commitment, "Direct");
  const classic = userProofClassic(pair.sign(payload));
  const c = verifyVoteProof({
    proof: classic,
    decision,
    voterPublicKey: pair.publicKey,
    commitment,
    kind: "Direct",
  });
  assert.equal(c.ok, true);
  assert.equal(c.kind, "Classic");
});

test("createHybridTrustProof verifies as Hybrid", () => {
  const give = "//Alice//coali//u//t1//trust";
  const recv = "//Alice//coali//u//t2//trust";
  const trusted = new Keyring({ type: "sr25519", ss58Format: 42 }).addFromUri(recv);
  const hybrid = createHybridTrustProof({
    uri: give,
    trustedPublicKey: trusted.publicKey,
    categoryId: 1,
    action: "Give",
    nonce: 0,
  });
  const v = verifyTrustProof({
    proof: hybrid.proof,
    trusterPublicKey: hybrid.publicKey,
    trustedPublicKey: trusted.publicKey,
    categoryId: 1,
    action: "Give",
    nonce: 0,
  });
  assert.equal(v.ok, true);
  assert.equal(v.kind, "Hybrid");
});

test("PQ extension message changes when the call bytes change", () => {
  const { publicKey, secretKey } = mldsaKeypairFromSeed(hexToU8a(vec.seed32));
  const chainTag = stringToU8a("coali-01");
  const parts = {
    callU8a: new Uint8Array([1, 2, 3, 4, 5]),
    eraU8a: new Uint8Array([0]),
    nonce: 7,
    tip: 0n,
    metadataMode: 0,
    genesisHash: new Uint8Array(32),
    blockHash: new Uint8Array(32),
  };
  const msg = pqExtensionMessage(chainTag, parts);
  const sig = mldsaSign(msg, secretKey, { deterministic: true });
  assertCallChangesBreakPq(chainTag, parts, sig, publicKey, mldsaVerify);
});
