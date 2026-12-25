// Sign real Israel 3 / Emunify relayer calls for the local 217 fork.
// Reads ATTESTER_URI and seeds from the process environment. Never prints them.
// Refuses any endpoint that is not a local fork, and refuses spec other than 217.
// Usage: APP=israel3|emunify CHAIN_WS=ws://... node rehearse-fork-217-real-replay.mjs

import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { stringToU8a, u8aToHex } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import {
  commitmentOf, uuidBytes, votePayloadV2, trustPayloadV2, userProofHybrid,
} from "../../relayer/voteCodec.mjs";
import { mldsaKeypairFromSeed, mldsaKeypairFromUri, mldsaSign, parseSeedEnv } from "../../relayer/mlDsa.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS, ensurePqExtensionRegistered, signWithOptionalPq,
} from "../../relayer/pqExtension.mjs";

const APP = process.env.APP;
const WS = process.env.CHAIN_WS;
const CHAIN_TAG = stringToU8a(process.env.CHAIN_TAG || "coali-01");
if (APP !== "israel3" && APP !== "emunify") throw new Error("APP must be israel3 or emunify");
if (!WS) throw new Error("CHAIN_WS missing");
if (/testnet\.zooz\.network|mainnet/i.test(WS)) throw new Error("refusing a live chain endpoint");

function env(name, fallback) {
  const v = process.env[name] ?? fallback;
  if (v === undefined || v === "") throw new Error(`${name} missing`);
  return v;
}

async function rest(path) {
  const url = env("SUPABASE_URL").replace(/\/$/, "");
  const key = env("SUPABASE_SERVICE_ROLE_KEY");
  const res = await fetch(`${url}/rest/v1/${path}`, {
    headers: { apikey: key, Authorization: `Bearer ${key}` },
  });
  if (!res.ok) throw new Error(`supabase ${res.status}`);
  return res.json();
}

function canonicalJson(v) {
  if (Array.isArray(v)) return `[${v.map(canonicalJson).join(",")}]`;
  if (v && typeof v === "object") {
    return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canonicalJson(v[k])}`).join(",")}}`;
  }
  return JSON.stringify(v);
}

function loadMldsa(name) {
  const raw = process.env[name];
  if (!raw) return null;
  return mldsaKeypairFromSeed(parseSeedEnv(name, raw));
}

await cryptoWaitReady();
const api = await ApiPromise.create({
  provider: new WsProvider(WS, 1000, undefined, 180000),
  noInitWarn: true,
  signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
});
ensurePqExtensionRegistered(api);
if (api.runtimeVersion.specVersion.toNumber() !== 217) {
  throw new Error(`fork spec ${api.runtimeVersion.specVersion.toNumber()} is not 217`);
}

const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const attester = keyring.addFromUri(env("ATTESTER_URI"));
const trustAttester = process.env.TRUST_ATTESTER_URI ? keyring.addFromUri(process.env.TRUST_ATTESTER_URI) : attester;
const identityAttester = keyring.addFromUri(env("IDENTITY_ATTESTER_URI", env("ATTESTER_URI")));
const master = env("VOTER_MASTER_SEED");
const attesterMldsa = loadMldsa("ATTESTER_MLDSA_SEED");
const trustMldsa = trustAttester.address === attester.address ? attesterMldsa : loadMldsa("TRUST_ATTESTER_MLDSA_SEED");
const identityMldsa = identityAttester.address === attester.address
  ? attesterMldsa
  : loadMldsa("IDENTITY_ATTESTER_MLDSA_SEED") ?? attesterMldsa;

const pending = await rest(`chain_outbox?select=id,kind,status&network=eq.testnet&status=in.(pending,sent,failed)&limit=20`);
const lastDecision = (await rest(`chain_outbox?select=id,kind,decision_id,payload&network=eq.testnet&kind=eq.decision&status=eq.confirmed&order=id.desc&limit=1`))[0];
const lastVote = (await rest(`chain_outbox?select=id,kind,decision_id,payload&network=eq.testnet&kind=eq.vote&status=eq.confirmed&order=id.desc&limit=1`))[0];
const lastTrust = (await rest(`chain_outbox?select=id,kind,payload&network=eq.testnet&kind=eq.trust&status=eq.confirmed&order=id.desc&limit=1`))[0];

const report = {
  app: APP,
  attester: attester.address,
  trustAttester: trustAttester.address,
  identityAttester: identityAttester.address,
  attesterOnChain: (await api.query.coaliLedger.attesters(attester.address)).isSome,
  trustAttesterOnChain: (await api.query.coaliLedger.attesters(trustAttester.address)).isSome,
  identityOnChain: (await api.query.proofOfTrust.identityAttesters(identityAttester.address)).isSome,
  pq: {
    attester: (await api.query.pqKeys.accountPqKeys(attester.address)).isSome,
    trust: (await api.query.pqKeys.accountPqKeys(trustAttester.address)).isSome,
    identity: (await api.query.pqKeys.accountPqKeys(identityAttester.address)).isSome,
  },
  electorate: (await api.query.coaliLedger.electorate(attester.address)).toNumber(),
  pending: pending.length,
  lastConfirmed: {
    decision: lastDecision ? { id: lastDecision.id, decision_id: lastDecision.decision_id, onChain: (await api.query.coaliLedger.decisions(uuidBytes(lastDecision.decision_id))).isSome } : null,
    vote: lastVote ? { id: lastVote.id, decision_id: lastVote.decision_id } : null,
    trust: lastTrust ? { id: lastTrust.id, category_id: lastTrust.payload.category_id, action: lastTrust.payload.action } : null,
  },
  signed: [],
};

if (!report.attesterOnChain) throw new Error("real attester is not a ledger attester on the fork");
if (report.pq.attester && !attesterMldsa) throw new Error("attester PQ key is on chain and ATTESTER_MLDSA_SEED is missing");

async function signCall(tx, signer, mldsa, label) {
  const nonce = (await api.rpc.system.accountNextIndex(signer.address)).toNumber()
    + report.signed.filter((s) => s.signer === signer.address).length;
  const { signed } = await signWithOptionalPq(api, tx, signer, {
    nonce,
    chainTag: CHAIN_TAG,
    mldsa: report.pq[signer.address === attester.address ? "attester" : signer.address === trustAttester.address ? "trust" : "identity"] ? mldsa : null,
  });
  report.signed.push({ label, signer: signer.address, nonce, hash: signed.hash.toHex(), hex: signed.toHex() });
}

const newDecision = APP === "israel3"
  ? "aaaaaaaa-bbbb-4ccc-8ddd-100000000217"
  : "aaaaaaaa-bbbb-4ccc-8ddd-200000000217";
const content = canonicalJson({
  options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }],
  question: `${APP} real replay 217?`,
});
const category = lastDecision?.payload?.category_id ?? (APP === "israel3" ? 7 : 22);
const endsAt = Date.now() + 2 * 3600_000;
const maxVoters = Math.max(1, Math.min(report.electorate || 1, 10));
await signCall(
  api.tx.coaliLedger.registerDecision(uuidBytes(newDecision), u8aToHex(stringToU8a(content)), category, endsAt, maxVoters),
  attester,
  attesterMldsa,
  "registerDecision",
);

if (lastVote?.payload?.user_id) {
  const uri = `${master}//coali//u//${lastVote.payload.user_id}//vote//${newDecision}`;
  const voter = keyring.addFromUri(uri);
  const mldsaVote = mldsaKeypairFromUri(uri);
  const commitment = commitmentOf(newDecision, lastVote.payload.option_id || "yes", lastVote.payload.salt || "11".repeat(32));
  const payload = votePayloadV2(newDecision, voter.publicKey, commitment, lastVote.payload.kind || "Direct", mldsaVote.publicKey, CHAIN_TAG);
  const proof = userProofHybrid(voter.sign(payload), mldsaVote.publicKey, mldsaSign(payload, mldsaVote.secretKey));
  await signCall(
    api.tx.coaliLedger.recordVote(uuidBytes(newDecision), voter.address, commitment, lastVote.payload.kind || "Direct", proof),
    attester,
    attesterMldsa,
    "recordVote",
  );
  report.vote = { voter: voter.address, decision: newDecision };
}

if (lastTrust?.payload?.truster_id && lastTrust?.payload?.trusted_id) {
  const version = Number(lastTrust.payload.key_version ?? 1);
  const giveUri = version >= 2
    ? `${master}//coali//u//${lastTrust.payload.truster_id}//trust//give//${lastTrust.payload.trusted_id}`
    : `${master}//coali//u//${lastTrust.payload.truster_id}//trust//give`;
  const truster = keyring.addFromUri(giveUri);
  const trusted = keyring.addFromUri(`${master}//coali//u//${lastTrust.payload.trusted_id}//trust`);
  const trustCategory = 7;
  if (!(await api.query.proofOfTrust.verified(truster.address)).isSome) {
    if (!report.identityOnChain) throw new Error("truster is not verified and identity attester is missing");
    await signCall(api.tx.proofOfTrust.attestIdentity(truster.address, true), identityAttester, identityMldsa, "attestIdentity");
  }
  const nonceTrust = (await api.query.coaliLedger.trustNonces(truster.address)).toNumber();
  const mldsaTrust = mldsaKeypairFromUri(giveUri);
  const encU32 = (n) => api.createType("u32", n).toU8a();
  const trustPayload = trustPayloadV2(truster.publicKey, trusted.publicKey, trustCategory, "Give", nonceTrust, mldsaTrust.publicKey, CHAIN_TAG, encU32);
  const trustProof = userProofHybrid(truster.sign(trustPayload), mldsaTrust.publicKey, mldsaSign(trustPayload, mldsaTrust.secretKey));
  await signCall(
    api.tx.coaliLedger.recordTrust(truster.address, trusted.address, trustCategory, "Give", nonceTrust, trustProof),
    trustAttester,
    trustMldsa,
    "recordTrust",
  );
  report.trust = { truster: truster.address, trusted: trusted.address, category: trustCategory };
}

console.log(JSON.stringify(report));
await api.disconnect();
