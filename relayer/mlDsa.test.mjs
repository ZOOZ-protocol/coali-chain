import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { hexToU8a, u8aToHex } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import {
  mldsaSeedFromUri,
  mldsaKeypairFromSeed,
  mldsaSign,
  mldsaVerify,
  ML_DSA_65_PK_LEN,
  ML_DSA_65_SIG_LEN,
} from "./mlDsa.mjs";
import { assertCallChangesBreakPq, pqExtensionMessage } from "./pqExtension.mjs";
import { parseWalletProof, userProofClassic, userProofHybrid } from "./voteCodec.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const vec = JSON.parse(readFileSync(join(root, "docs/pq/test-vectors.json"), "utf8"));

test("mldsa seed derivation matches the fixed vector", async () => {
  await cryptoWaitReady();
  const seed = mldsaSeedFromUri(vec.uri);
  assert.equal(u8aToHex(seed), vec.seed32);
});

test("noble signs and verifies the fixed vector (deterministic)", async () => {
  await cryptoWaitReady();
  const { publicKey, secretKey } = mldsaKeypairFromSeed(hexToU8a(vec.seed32));
  const msg = hexToU8a(vec.message);
  const sig = mldsaSign(msg, secretKey, { deterministic: true });
  assert.equal(publicKey.length, ML_DSA_65_PK_LEN);
  assert.equal(sig.length, ML_DSA_65_SIG_LEN);
  assert.equal(mldsaVerify(sig, msg, publicKey), true);
  const pkFile = readFileSync(join(root, "docs/pq/test-vector-pk.hex"), "utf8").trim();
  const sigFile = readFileSync(join(root, "docs/pq/test-vector-sig.hex"), "utf8").trim();
  assert.equal(u8aToHex(publicKey), pkFile);
  assert.equal(u8aToHex(sig), sigFile);
});

test("PQ extension message changes when the call bytes change", async () => {
  await cryptoWaitReady();
  const { publicKey, secretKey } = mldsaKeypairFromSeed(hexToU8a(vec.seed32));
  const chainTag = new TextEncoder().encode("coali-01");
  const callU8a = new Uint8Array([1, 2, 3, 4, 5]);
  const parts = {
    callU8a,
    eraU8a: new Uint8Array([0]),
    nonce: 0,
    tip: 0n,
    metadataMode: 0,
    genesisHash: new Uint8Array(32),
    blockHash: new Uint8Array(32),
  };
  const msg = pqExtensionMessage(chainTag, parts);
  const sig = mldsaSign(msg, secretKey, { deterministic: true });
  assertCallChangesBreakPq(chainTag, parts, sig, publicKey, mldsaVerify);
});

test("parseWalletProof accepts classic hex and hybrid object", () => {
  const classic = parseWalletProof({ voter_signature: "0x" + "ab".repeat(64) });
  assert.equal(classic.kind, "Classic");
  const hybrid = parseWalletProof({
    voter_signature: {
      classic: "0x" + "cd".repeat(64),
      mldsa_pk: "0x" + "11".repeat(1952),
      mldsa_sig: "0x" + "22".repeat(3309),
    },
  });
  assert.equal(hybrid.kind, "Hybrid");
  assert.equal(hybrid.mldsaPk.length, 1952);
  const wrapped = userProofClassic(classic.classicBytes);
  assert.ok(wrapped.Classic);
  const h = userProofHybrid(hybrid.classicBytes, hybrid.mldsaPk, hybrid.mldsaSig);
  assert.ok(h.Hybrid);
});
