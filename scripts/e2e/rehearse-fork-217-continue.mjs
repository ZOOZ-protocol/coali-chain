// Continue the fork 217 rehearsal after catalog lots. No testnet write.
import { readFileSync, writeFileSync } from "node:fs";
import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { u8aToHex, stringToU8a } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import {
  commitmentOf, uuidBytes, votePayloadV2, trustPayloadV2, userProofHybrid, userProofClassic,
} from "../../relayer/voteCodec.mjs";
import { mldsaKeypairFromUri, mldsaSign } from "../../relayer/mlDsa.mjs";
import { registerPayload } from "../../relayer/registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS, ensurePqExtensionRegistered, signWithOptionalPq,
} from "../../relayer/pqExtension.mjs";

const WS = "ws://127.0.0.1:9945";
const CHAIN_TAG = stringToU8a("coali-01");
const REPORT = "/tmp/rehearse-fork-217.json";
const CAT0 = [
  "0x5beb6fd5774c409f816b372b727a32d5",
  "0x71a57fe76dca4ad2b9f7d9f3ac680988",
];

await cryptoWaitReady();
const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const alice = keyring.addFromUri("//Alice");
const bob = keyring.addFromUri("//Bob");
const charlie = keyring.addFromUri("//Charlie");
const pq = {
  [alice.address]: mldsaKeypairFromUri("//Alice//217//pq"),
  [bob.address]: mldsaKeypairFromUri("//Bob//217//pq"),
  [charlie.address]: mldsaKeypairFromUri("//Charlie//217//pq"),
};

let provider;
let api;
const report = JSON.parse(readFileSync(REPORT, "utf8"));

async function connect() {
  if (api) await api.disconnect();
  provider = new WsProvider(WS, 1000, undefined, 180000);
  api = await ApiPromise.create({
    provider,
    noInitWarn: true,
    signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
  });
  ensurePqExtensionRegistered(api);
}

async function newBlock(transactions) {
  return provider.send("dev_newBlock", [transactions ? { transactions } : { count: 1 }]);
}

function dispatchError(err) {
  if (!err) return null;
  if (err.isModule) {
    const m = api.registry.findMetaError(err.asModule);
    return `${m.section}.${m.name}`;
  }
  return err.toString();
}

async function eventsAt(hash) {
  const apiAt = await api.at(hash);
  const records = await apiAt.query.system.events();
  return records.map(({ event }) => {
    const item = { section: event.section, method: event.method };
    if (event.section === "sudo" && event.method === "Sudid") {
      item.sudid = event.data[0].isErr ? dispatchError(event.data[0].asErr) : "ok";
    }
    if (event.section === "system" && event.method === "ExtrinsicFailed") {
      item.error = dispatchError(event.data[0]);
    }
    return item;
  });
}

async function apply(tx, signer, label, { allowError } = {}) {
  const nonce = (await api.rpc.system.accountNextIndex(signer.address)).toNumber();
  const mldsa = (await api.query.pqKeys.accountPqKeys(signer.address)).isSome ? pq[signer.address] : null;
  const { signed } = await signWithOptionalPq(api, tx, signer, { nonce, chainTag: CHAIN_TAG, mldsa });
  const hash = await newBlock([signed.toHex()]);
  await connect();
  const block = await api.rpc.chain.getBlock(hash);
  const included = block.block.extrinsics.some((ex) => ex.hash.toHex() === signed.hash.toHex());
  if (!included) throw new Error(`${label} was not included in ${hash}`);
  const ev = await eventsAt(hash);
  const failed = ev.find((e) => e.method === "ExtrinsicFailed" || (e.sudid && e.sudid !== "ok"));
  const err = failed ? (failed.error || failed.sudid) : null;
  if (err && err !== allowError) throw new Error(`${label} failed: ${err} in ${hash}`);
  if (!ev.some((e) => e.method === "ExtrinsicSuccess" || e.method === "Sudid") && !allowError) {
    throw new Error(`${label} produced no success event in ${hash}: ${ev.map((e) => e.section + "." + e.method).join(",")}`);
  }
  return { hash, events: ev, error: err };
}

async function registerPq(signer, label) {
  if ((await api.query.pqKeys.accountPqKeys(signer.address)).isSome) return;
  const keys = pq[signer.address];
  const payload = registerPayload(CHAIN_TAG, signer.address, keys.publicKey);
  const sig = mldsaSign(payload, keys.secretKey);
  await apply(
    api.tx.pqKeys.registerPqKey(u8aToHex(keys.publicKey), u8aToHex(sig), null),
    signer,
    `${label} registerPqKey`,
  );
}

function save() {
  writeFileSync(REPORT, JSON.stringify(report, null, 2));
}

function voteTicket(voter, decisionId, nullifier) {
  const payload = api.registry
    .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8, bool, Option<[u8;2]>)", [
      u8aToHex(stringToU8a("zooz/ticket/vote/v1")),
      CHAIN_TAG,
      decisionId,
      voter.address,
      nullifier,
      3,
      true,
      null,
    ])
    .toU8a();
  return {
    nullifier: u8aToHex(nullifier),
    level: 3,
    over18: true,
    attester: alice.address,
    countsForCountry: null,
    signature: userProofClassic(alice.sign(payload)),
  };
}

await connect();
if (api.runtimeVersion.specVersion.toNumber() !== 217) throw new Error("fork is not 217");
if ((await api.query.coaliLedger.categories.keys()).length !== 6977) throw new Error("catalog incomplete");

if (!(await api.query.proofOfTrust.identityAttesters(alice.address)).isSome) {
  await apply(api.tx.sudo.sudo(api.tx.proofOfTrust.addIdentityAttester(alice.address)), alice, "addIdentityAttester");
}
// Live flag is true: an attester without a PQ key cannot send any tx, including sudo.
await provider.send("dev_setStorage", [{ PqKeys: { AttesterPqRequired: false } }]);
await newBlock();
await connect();
await registerPq(alice, "alice");
await registerPq(bob, "bob");
await registerPq(charlie, "charlie");
await provider.send("dev_setStorage", [{ PqKeys: { AttesterPqRequired: true } }]);
await newBlock();
await connect();
if (!(await api.query.pqKeys.attesterPqRequired()).isTrue) throw new Error("AttesterPqRequired not restored");
await apply(api.tx.coaliLedger.setElectorate(bob.address, 1000), alice, "electorate bob");
await apply(api.tx.coaliLedger.setElectorate(charlie.address, 1000), alice, "electorate charlie");
report.electorate = {
  bob: (await api.query.coaliLedger.electorate(bob.address)).toNumber(),
  charlie: (await api.query.coaliLedger.electorate(charlie.address)).toNumber(),
};
if (report.electorate.bob !== 1000 || report.electorate.charlie !== 1000) {
  throw new Error(`electorate not set: ${JSON.stringify(report.electorate)}`);
}

async function replay(label, attester, decisionUuid, category) {
  const id = uuidBytes(decisionUuid);
  const content = stringToU8a(JSON.stringify({
    options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }],
    question: `${label} fork 217 replay?`,
  }));
  const endsAt = Date.now() + 2 * 3600_000;
  await apply(
    api.tx.coaliLedger.registerDecision(id, u8aToHex(content), category, endsAt, 10),
    attester,
    `${label} registerDecision`,
  );
  const later = endsAt + 3600_000;
  await apply(api.tx.coaliLedger.changeEndsAt(id, later), attester, `${label} changeEndsAt`);

  const voteUri = `//fork217//${label}//vote`;
  const voter = keyring.addFromUri(voteUri);
  const mldsaVote = mldsaKeypairFromUri(voteUri);
  const commitment = commitmentOf(decisionUuid, "yes", "11".repeat(32));
  const votePayload = votePayloadV2(decisionUuid, voter.publicKey, commitment, "Direct", mldsaVote.publicKey, CHAIN_TAG);
  const voteProof = userProofHybrid(voter.sign(votePayload), mldsaVote.publicKey, mldsaSign(votePayload, mldsaVote.secretKey));
  await apply(
    api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", voteProof),
    attester,
    `${label} recordVote`,
  );
  const locked = await apply(
    api.tx.coaliLedger.changeEndsAt(id, later + 3600_000),
    attester,
    `${label} changeEndsAt locked`,
    { allowError: "coaliLedger.EndDateLocked" },
  );

  const giveUri = `//fork217//${label}//give`;
  const truster = keyring.addFromUri(giveUri);
  const trusted = keyring.addFromUri(`//fork217//${label}//recv`);
  await apply(api.tx.proofOfTrust.attestIdentity(truster.address, true), alice, `${label} attestIdentity`);
  const nonceTrust = (await api.query.coaliLedger.trustNonces(truster.address)).toNumber();
  const mldsaTrust = mldsaKeypairFromUri(giveUri);
  const encU32 = (n) => api.createType("u32", n).toU8a();
  const trustPayload = trustPayloadV2(truster.publicKey, trusted.publicKey, category, "Give", nonceTrust, mldsaTrust.publicKey, CHAIN_TAG, encU32);
  const trustProof = userProofHybrid(truster.sign(trustPayload), mldsaTrust.publicKey, mldsaSign(trustPayload, mldsaTrust.secretKey));
  await apply(
    api.tx.coaliLedger.recordTrust(truster.address, trusted.address, category, "Give", nonceTrust, trustProof),
    attester,
    `${label} recordTrust`,
  );

  const decision = await api.query.coaliLedger.decisions(id);
  if (decision.isNone) throw new Error(`${label} decision missing after replay`);
  return {
    label,
    category,
    voteCount: (await api.query.coaliLedger.voteCount(id)).toNumber(),
    uncertifiedVotes: (await api.query.coaliLedger.uncertifiedVoteCount(id)).toNumber(),
    certifiedVotes: (await api.query.coaliLedger.certifiedVoteCount(id)).toNumber(),
    endDateLocked: locked.error === "coaliLedger.EndDateLocked",
    trustRecorded: (await api.query.coaliLedger.trustEdges(truster.address, trusted.address, category)).isSome,
    registeredBy: decision.unwrap().registeredBy.toString(),
  };
}

if (report.standinReplays?.length === 2) {
  console.log("stand-in replays already recorded");
} else {
  report.standinReplays = [];
  report.standinReplays.push(await replay("israel3", bob, "aaaaaaaa-bbbb-4ccc-8ddd-000000000217", 7));
  report.standinReplays.push(await replay("emunify", charlie, "aaaaaaaa-bbbb-4ccc-8ddd-000000000218", 19));
  save();
}

const kyc = keyring.addFromUri("//fork217//kyc");
await provider.send("dev_setStorage", [{
  System: { Account: [[[kyc.address], { providers: 1, data: { free: "1000000000000" } }]] },
}]);
await newBlock();
await connect();
const expiresAt = Date.now() + 86_400_000;
if ((await api.query.identity.kycAttestations(kyc.address)).length === 0) {
  await apply(api.tx.identity.attestKyc(kyc.address, 3, true, expiresAt), alice, "attestKyc");
}
report.kycWritten = (await api.query.identity.kycAttestations(kyc.address)).toJSON();
if (!report.kycWritten?.length) throw new Error("KYC missing");
if (JSON.stringify(report.kycWritten).includes("country")) throw new Error("KYC still has a country field");

const certDecision = "0x" + "cd".repeat(16);
const certContent = u8aToHex(stringToU8a(JSON.stringify({
  options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }],
  question: "certified 217?",
})));
if ((await api.query.coaliLedger.decisions(certDecision)).isNone) {
  await apply(
    api.tx.coaliLedger.registerDecision(certDecision, certContent, 21, Date.now() + 2 * 3600_000, 10),
    bob,
    "certified registerDecision",
  );
}
const certifiedVoter = keyring.addFromUri("//fork217//certified");
const certifiedCommitment = "0x" + "22".repeat(32);
const certifiedPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    certDecision,
    certifiedVoter.address,
    certifiedCommitment,
    0,
  ])
  .toU8a();
const nullifier = new Uint8Array(32).fill(9);
await apply(
  api.tx.coaliLedger.recordCertifiedVote(
    certDecision,
    certifiedVoter.address,
    certifiedCommitment,
    "Direct",
    userProofClassic(certifiedVoter.sign(certifiedPayload)),
    voteTicket(certifiedVoter, certDecision, nullifier),
  ),
  bob,
  "certified vote",
);
const second = keyring.addFromUri("//fork217//second");
const secondCommitment = "0x" + "33".repeat(32);
const secondPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    certDecision,
    second.address,
    secondCommitment,
    0,
  ])
  .toU8a();
const refused = await apply(
  api.tx.coaliLedger.recordCertifiedVote(
    certDecision,
    second.address,
    secondCommitment,
    "Direct",
    userProofClassic(second.sign(secondPayload)),
    voteTicket(second, certDecision, nullifier),
  ),
  bob,
  "second certified vote",
  { allowError: "coaliLedger.NullifierUsed" },
);
report.certified = {
  decision: certDecision,
  certifiedVotes: (await api.query.coaliLedger.certifiedVoteCount(certDecision)).toNumber(),
  uncertifiedVotes: (await api.query.coaliLedger.uncertifiedVoteCount(certDecision)).toNumber(),
  voteCount: (await api.query.coaliLedger.voteCount(certDecision)).toNumber(),
  secondRefused: refused.error,
};
if (report.certified.certifiedVotes !== 1) throw new Error("certified count");
if (report.certified.uncertifiedVotes !== 0) throw new Error("certified vote leaked into uncertified");
if (report.certified.secondRefused !== "coaliLedger.NullifierUsed") throw new Error("second vote not refused");

await apply(api.tx.identity.eraseKyc(), kyc, "eraseKyc");
report.kycAfterErase = (await api.query.identity.kycAttestations(kyc.address)).toJSON();
if ((report.kycAfterErase ?? []).length !== 0) throw new Error("KYC not erased");
if ((await api.query.coaliLedger.voteCount(certDecision)).toNumber() !== 1) {
  throw new Error("votes disappeared after KYC erasure");
}

const decisions = await api.query.coaliLedger.decisions.entries();
const afterIds = new Set(decisions.map(([k]) => k.args[0].toHex()));
const missingOriginals = report.before.decisionIds.filter((id) => !afterIds.has(id));
let voted = 0;
let uncertifiedMatch = 0;
for (const id of report.before.decisionIds) {
  const votes = (await api.query.coaliLedger.voteCount(id)).toNumber();
  const uncertified = (await api.query.coaliLedger.uncertifiedVoteCount(id)).toNumber();
  const certified = (await api.query.coaliLedger.certifiedVoteCount(id)).toNumber();
  if (votes > 0) voted += 1;
  if (uncertified === votes && certified === 0) uncertifiedMatch += 1;
}
report.final = {
  spec: api.runtimeVersion.specVersion.toNumber(),
  decisions: decisions.length,
  originalDecisionsKept: report.before.decisions - missingOriginals.length,
  missingOriginals,
  trusts: (await api.query.coaliLedger.trustEdges.keys()).length,
  originalTrusts: report.before.trusts,
  categories: (await api.query.coaliLedger.categories.keys()).length,
  lots: report.batches.length,
  originalVotedDecisions: voted,
  originalUncertifiedMatch: uncertifiedMatch,
  cat0: CAT0.map((id) => ({ id, present: afterIds.has(id) })),
};
report.finishedAt = new Date().toISOString();
save();
console.log(JSON.stringify({
  electorate: report.electorate,
  standinReplays: report.standinReplays,
  certified: report.certified,
  kycWritten: report.kycWritten,
  kycAfterErase: report.kycAfterErase,
  final: report.final,
}, null, 2));
await api.disconnect();
