#!/usr/bin/env node
// Manually register durable ML-DSA-65 keys for attesters (after runtime 211 + PQ-capable relayer).
// Env: CHAIN_WS, CHAIN_TAG, ATTESTER_URI, ATTESTER_MLDSA_SEED, and optionally
// TRUST_*/IDENTITY_*/KYC3_* URI + MLDSA_SEED pairs.
import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { stringToU8a, u8aToHex } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import { mldsaKeypairFromSeed, mldsaSign, parseSeedEnv } from "./mlDsa.mjs";
import { registerPayload } from "./registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS,
  ensurePqExtensionRegistered,
  hasRegisteredPqKey,
  signWithOptionalPq,
} from "./pqExtension.mjs";

const env = (k, d) => {
  const v = process.env[k] ?? d;
  if (v === undefined) throw new Error(`missing env ${k}`);
  return v;
};

await cryptoWaitReady();
const api = await ApiPromise.create({
  provider: new WsProvider(env("CHAIN_WS", "ws://127.0.0.1:9944")),
  noInitWarn: true,
  signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
});
ensurePqExtensionRegistered(api);
const keyring = new Keyring({ type: "sr25519", ss58Format: api.registry.chainSS58 ?? 42 });
const CHAIN_TAG = stringToU8a(env("CHAIN_TAG", "coali-01"));
if (CHAIN_TAG.length !== 8) throw new Error("CHAIN_TAG must be 8 bytes");

const roles = [
  ["ATTESTER_URI", "ATTESTER_MLDSA_SEED"],
  ["TRUST_ATTESTER_URI", "TRUST_ATTESTER_MLDSA_SEED"],
  ["IDENTITY_ATTESTER_URI", "IDENTITY_ATTESTER_MLDSA_SEED"],
  ["KYC3_ATTESTER_URI", "KYC3_ATTESTER_MLDSA_SEED"],
];

for (const [uriKey, seedKey] of roles) {
  const uri = process.env[uriKey];
  const seedRaw = process.env[seedKey];
  if (!uri && !seedRaw) continue;
  if (!uri || !seedRaw) {
    console.warn(`skip ${uriKey}/${seedKey}: both must be set together`);
    continue;
  }
  const pair = keyring.addFromUri(uri);
  const seed = parseSeedEnv(seedKey, seedRaw);
  const mldsa = mldsaKeypairFromSeed(seed);

  if (await hasRegisteredPqKey(api, pair.address)) {
    console.log(`${pair.address}: already registered, skip`);
    continue;
  }

  const payload = registerPayload(CHAIN_TAG, pair.address, mldsa.publicKey);
  const sig = mldsaSign(payload, mldsa.secretKey);
  const tx = api.tx.pqKeys.registerPqKey(u8aToHex(mldsa.publicKey), u8aToHex(sig), null);
  const nonce = (await api.rpc.system.accountNextIndex(pair.address)).toNumber();
  // First registration: no PQ on the extension yet.
  const { signed } = await signWithOptionalPq(api, tx, pair, {
    nonce,
    chainTag: CHAIN_TAG,
    mldsa: null,
    immortal: false,
  });

  await new Promise((resolve, reject) => {
    signed.send(({ status, dispatchError }) => {
      if (dispatchError) {
        const m = dispatchError.isModule ? api.registry.findMetaError(dispatchError.asModule) : null;
        reject(new Error(m ? `${m.section}.${m.name}` : dispatchError.toString()));
      } else if (status.isFinalized) {
        console.log(`${pair.address}: registered pk ${u8aToHex(mldsa.publicKey).slice(0, 18)}… @ ${status.asFinalized.toHex()}`);
        resolve();
      }
    }).catch(reject);
  });
}

await api.disconnect();
