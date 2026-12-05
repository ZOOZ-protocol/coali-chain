// Offline tests for durable wallet PQ registration (SDK 0.5.1).
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keyring } from "@polkadot/keyring";
import { cryptoWaitReady, mnemonicGenerate } from "@polkadot/util-crypto";
import { hexToU8a, stringToU8a, u8aEq, u8aToHex } from "@polkadot/util";
import {
  normalizeWords,
  walletPqUri,
  createPqRegistration,
  registerPayload,
  mldsaVerify,
  mldsaKeypairFromUri,
  mldsaSign,
  pqExtensionMessage,
  assertCallChangesBreakPq,
  CHAIN_TAG_DEFAULT,
} from "../dist/index.js";

await cryptoWaitReady();

const FIXED_SEED = `0x${"ab".repeat(32)}`;
const CHAIN_TAG = stringToU8a(CHAIN_TAG_DEFAULT);
const keyring = () => new Keyring({ type: "sr25519", ss58Format: 42 });

test("normalizeWords matches Israel 3 (trim, lower, collapse spaces)", () => {
  assert.equal(normalizeWords("  AbCd   EfG  "), "abcd efg");
  assert.equal(normalizeWords("ONE\tTWO\nTHREE"), "one two three");
});

test("walletPqUri: mnemonic normalisation and hex seed path", () => {
  assert.equal(walletPqUri("  AbCd   EfG  Hij  "), "abcd efg hij//coali//pq//wallet");
  assert.equal(walletPqUri(FIXED_SEED), `${FIXED_SEED}//coali//pq//wallet`);
  assert.equal(walletPqUri(FIXED_SEED.toUpperCase()), `${FIXED_SEED}//coali//pq//wallet`);
});

test("createPqRegistration from hex seed: sig verifies and matches registerPayload", () => {
  const addr = keyring().addFromUri(FIXED_SEED).address;
  const a = createPqRegistration({ mnemonicOrSeed: FIXED_SEED, account: addr, chainTag: CHAIN_TAG });
  const b = createPqRegistration({
    mnemonicOrSeed: FIXED_SEED.toUpperCase(),
    account: addr,
    chainTag: CHAIN_TAG,
  });
  assert.equal(a.uri, `${FIXED_SEED}//coali//pq//wallet`);
  assert.equal(a.mldsaPk, b.mldsaPk);
  assert.equal(a.oldMldsaSig, null);
  assert.equal(a.registerArgs[2], null);
  assert.ok(mldsaVerify(hexToU8a(a.mldsaSig), a.payload, a.mldsa.publicKey));
  assert.ok(u8aEq(a.payload, registerPayload(CHAIN_TAG, addr, a.mldsa.publicKey)));
});

test("createPqRegistration rejects account mismatch", () => {
  const other = keyring().addFromUri("//Bob").address;
  assert.throws(
    () => createPqRegistration({ mnemonicOrSeed: FIXED_SEED, account: other, chainTag: CHAIN_TAG }),
    /account mismatch/,
  );
});

test("mnemonic with spaces/caps: same durable PQ key as clean mnemonic", () => {
  const clean = mnemonicGenerate(12);
  const messy = `  ${clean.toUpperCase().split(" ").join("   ")}  `;
  assert.equal(normalizeWords(messy), clean);
  const addr = keyring().addFromUri(clean).address;
  const a = createPqRegistration({ mnemonicOrSeed: clean, account: addr, chainTag: CHAIN_TAG });
  const b = createPqRegistration({ mnemonicOrSeed: messy, account: addr, chainTag: CHAIN_TAG });
  assert.equal(a.uri, b.uri);
  assert.equal(a.mldsaPk, b.mldsaPk);
  assert.ok(a.uri.endsWith("//coali//pq//wallet"));
  assert.equal(a.uri.includes("//vote//"), false);
});

test("wallet PQ uri is distinct from a vote uri (different ML-DSA keys)", () => {
  const voteUri = `${FIXED_SEED}//coali//vote//11111111-2222-4333-8444-555555555555`;
  const walletUri = walletPqUri(FIXED_SEED);
  assert.notEqual(voteUri, walletUri);
  assert.notEqual(
    u8aToHex(mldsaKeypairFromUri(voteUri).publicKey),
    u8aToHex(mldsaKeypairFromUri(walletUri).publicKey),
  );
});

test("PQ extension message covers tip: transfer-shaped call digest changes with tip", () => {
  const mldsa = mldsaKeypairFromUri(walletPqUri(FIXED_SEED));
  const parts = {
    callU8a: new Uint8Array([0x05, 0x00, 0x01, 0x02, 0x03]),
    eraU8a: new Uint8Array([0]),
    nonce: 1,
    tip: 1000n,
    metadataMode: 0,
    genesisHash: new Uint8Array(32),
    blockHash: new Uint8Array(32),
  };
  const msg = pqExtensionMessage(CHAIN_TAG, parts);
  const sig = mldsaSign(msg, mldsa.secretKey, { deterministic: true });
  assertCallChangesBreakPq(CHAIN_TAG, parts, sig, mldsa.publicKey, mldsaVerify);
  assert.equal(u8aEq(msg, pqExtensionMessage(CHAIN_TAG, { ...parts, tip: 0n })), false);
});
