#!/usr/bin/env node
// End-to-end PQ checks on a local chain (scripts/local-net.sh + release node with runtime 211).
// No Supabase/outbox. Exercises: hybrid vote, hybrid trust, attester register + batch_all,
// classic UserProof still accepted while HybridRequired=false, PQ sig rejects tweaked call.
import { ApiPromise, WsProvider, Keyring } from "@polkadot/api";
import { stringToU8a, u8aToHex, hexToU8a, compactAddLength, u8aConcat } from "@polkadot/util";
import { blake2AsU8a, cryptoWaitReady } from "@polkadot/util-crypto";
import { randomBytes } from "node:crypto";
import { mldsaKeypairFromUri, mldsaKeypairFromSeed, mldsaSign, mldsaVerify } from "../../relayer/mlDsa.mjs";
import {
  commitmentOf,
  votePayload,
  votePayloadV2,
  trustPayloadV2,
  userProofClassic,
  userProofHybrid,
} from "../../relayer/voteCodec.mjs";
import { registerPayload } from "../../relayer/registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS,
  ensurePqExtensionRegistered,
  hasRegisteredPqKey,
  signWithOptionalPq,
  assertCallChangesBreakPq,
} from "../../relayer/pqExtension.mjs";

const WS = process.env.CHAIN_WS || "ws://127.0.0.1:9944";
const CHAIN_TAG = stringToU8a(process.env.CHAIN_TAG || "coali-01");
const MASTER = process.env.VOTER_MASTER_SEED || "//Alice";

await cryptoWaitReady();
const api = await ApiPromise.create({
  provider: new WsProvider(WS),
  noInitWarn: true,
  signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
});
ensurePqExtensionRegistered(api);
const spec = api.runtimeVersion.specVersion.toNumber();
if (spec < 211) {
  console.error(`need runtime spec >= 211 (got ${spec})`);
  process.exit(1);
}
const keyring = new Keyring({ type: "sr25519", ss58Format: api.registry.chainSS58 ?? 42 });
const alice = keyring.addFromUri("//Alice");
const encU32 = (n) => api.createType("u32", n).toU8a();

async function sendFinalized(signed) {
  return new Promise((resolve, reject) => {
    signed.send(({ status, dispatchError }) => {
      if (dispatchError) {
        const m = dispatchError.isModule ? api.registry.findMetaError(dispatchError.asModule) : null;
        reject(new Error(m ? `${m.section}.${m.name}` : dispatchError.toString()));
      } else if (status.isFinalized) resolve(status.asFinalized.toHex());
    }).catch(reject);
  });
}

async function sudo(call) {
  const nonce = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const tx = api.tx.sudo.sudo(call);
  const { signed } = await signWithOptionalPq(api, tx, alice, { nonce, chainTag: CHAIN_TAG, mldsa: null });
  return sendFinalized(signed);
}

console.log(`connected spec=${spec} genesis=${api.genesisHash.toHex()}`);

// Ensure Alice is a ledger attester (local preset usually is; add if missing).
if (!(await api.query.coaliLedger.attesters(alice.address)).isSome) {
  await sudo(api.tx.coaliLedger.addAttester(alice.address));
  console.log("added Alice as attester");
}

// Cap on registerDecision must be ≤ published electorate for the app (Alice).
{
  const electorate = (await api.query.coaliLedger.electorate(alice.address)).toNumber();
  if (electorate < 1000) {
    const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.setElectorate(alice.address, 1000),
      alice,
      { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
    );
    await sendFinalized(signed);
    console.log("electorate set to 1000");
  }
}

const decisionId = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const id = hexToU8a(`0x${decisionId.replace(/-/g, "")}`);
const endsAt = Date.now() + 2 * 3600_000;
if ((await api.query.coaliLedger.decisions(id)).isNone) {
  const content = stringToU8a('{"q":"pq?"}');
  const nonce = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.coaliLedger.registerDecision(id, u8aToHex(content), 0, endsAt, 10),
    alice,
    { nonce, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendFinalized(signed);
  console.log("registered decision");
}

// --- Classic vote still accepted (HybridRequired default false) ---
{
  const uri = `${MASTER}//coali//u//classic-user//vote//${decisionId}`;
  const voter = keyring.addFromUri(uri);
  if ((await api.query.coaliLedger.votes(id, voter.address)).isNone) {
    const salt = "aa".repeat(32);
    const commitment = commitmentOf(decisionId, "yes", salt);
    const payload = votePayload(decisionId, voter.publicKey, commitment, "Direct", CHAIN_TAG);
    const proof = userProofClassic(voter.sign(payload));
    const nonce = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
      alice,
      { nonce, chainTag: CHAIN_TAG, mldsa: null },
    );
    await sendFinalized(signed);
  }
  console.log("classic vote OK");
}

// --- Hybrid vote ---
{
  const uri = `${MASTER}//coali//u//hybrid-user//vote//${decisionId}`;
  const voter = keyring.addFromUri(uri);
  if ((await api.query.coaliLedger.votes(id, voter.address)).isNone) {
    const mldsa = mldsaKeypairFromUri(uri);
    const salt = "bb".repeat(32);
    const commitment = commitmentOf(decisionId, "no", salt);
    const payload = votePayloadV2(decisionId, voter.publicKey, commitment, "Direct", mldsa.publicKey, CHAIN_TAG);
    const proof = userProofHybrid(voter.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
    const nonce = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
      alice,
      { nonce, chainTag: CHAIN_TAG, mldsa: null },
    );
    await sendFinalized(signed);
  }
  console.log("hybrid vote OK");
}

// --- Hybrid trust (category 1 = economy, seeded at genesis) ---
{
  const TRUST_CATEGORY = 1;
  const giveU = `${MASTER}//coali//u//t1//trust//give//t2`;
  const recvU = `${MASTER}//coali//u//t2//trust`;
  const truster = keyring.addFromUri(giveU);
  const trusted = keyring.addFromUri(recvU);
  const mldsa = mldsaKeypairFromUri(giveU);
  // Identity attest so trust counts (optional on local).
  if ((await api.query.proofOfTrust.identityAttesters(alice.address)).isSome) {
    if (!(await api.query.proofOfTrust.verified(truster.address)).isSome) {
      const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
      const { signed } = await signWithOptionalPq(api, api.tx.proofOfTrust.attestIdentity(truster.address, true), alice, {
        nonce: n,
        chainTag: CHAIN_TAG,
        mldsa: null,
      });
      await sendFinalized(signed);
    }
  }
  const nonceTrust = (await api.query.coaliLedger.trustNonces(truster.address)).toNumber();
  const payload = trustPayloadV2(
    truster.publicKey,
    trusted.publicKey,
    TRUST_CATEGORY,
    "Give",
    nonceTrust,
    mldsa.publicKey,
    CHAIN_TAG,
    encU32,
  );
  const proof = userProofHybrid(truster.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.coaliLedger.recordTrust(truster.address, trusted.address, TRUST_CATEGORY, "Give", nonceTrust, proof),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendFinalized(signed);
  console.log("hybrid trust OK");
}

// --- Register Alice PQ key, then batch_all votes with CheckPqSignature ---
const aliceSeed = process.env.ATTESTER_MLDSA_SEED ? hexToU8a(process.env.ATTESTER_MLDSA_SEED) : randomBytes(32);
const aliceMldsa = mldsaKeypairFromSeed(aliceSeed);
if (!(await hasRegisteredPqKey(api, alice.address))) {
  const payload = registerPayload(CHAIN_TAG, alice.address, aliceMldsa.publicKey);
  const sig = mldsaSign(payload, aliceMldsa.secretKey);
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.pqKeys.registerPqKey(u8aToHex(aliceMldsa.publicKey), u8aToHex(sig), null),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendFinalized(signed);
  console.log("registered Alice PQ key", u8aToHex(aliceSeed));
} else {
  console.log("Alice PQ key already registered");
}

const voteTxs = [];
for (const user of ["batch-a", "batch-b"]) {
  const uri = `${MASTER}//coali//u//${user}//vote//${decisionId}`;
  const voter = keyring.addFromUri(uri);
  const mldsa = mldsaKeypairFromUri(uri);
  const salt = Buffer.from(user).toString("hex").padEnd(64, "0").slice(0, 64);
  const commitment = commitmentOf(decisionId, "yes", salt);
  if ((await api.query.coaliLedger.votes(id, voter.address)).isSome) continue;
  const payload = votePayloadV2(decisionId, voter.publicKey, commitment, "Direct", mldsa.publicKey, CHAIN_TAG);
  const proof = userProofHybrid(voter.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
  voteTxs.push(api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof));
}
if (voteTxs.length) {
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed, mldsaSig } = await signWithOptionalPq(api, api.tx.utility.batchAll(voteTxs), alice, {
    nonce: n,
    chainTag: CHAIN_TAG,
    mldsa: aliceMldsa,
  });
  if (!mldsaSig) throw new Error("expected CheckPqSignature on batch");
  // Unit-level: tweaking the call must invalidate the PQ message.
  const callU8a = api.tx.utility.batchAll(voteTxs).method.toU8a();
  const header = await api.rpc.chain.getHeader();
  const era = api.registry.createType("ExtrinsicEra", { current: header.number.toNumber(), period: 64 });
  assertCallChangesBreakPq(
    CHAIN_TAG,
    {
      callU8a,
      eraU8a: era.toU8a(),
      nonce: n,
      tip: 0n,
      metadataMode: 0,
      genesisHash: api.genesisHash,
      blockHash: header.hash,
    },
    mldsaSig,
    aliceMldsa.publicKey,
    mldsaVerify,
  );
  await sendFinalized(signed);
  console.log(`batch_all ${voteTxs.length} hybrid votes with CheckPqSignature OK`);
}

console.log("pq-local: all checks passed");
await api.disconnect();
