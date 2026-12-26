// Fork-only 213→217 rehearsal. No testnet write.
// Usage: node rehearse-fork-217.mjs

import { readFileSync, writeFileSync } from "node:fs";
import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { u8aToHex, stringToU8a } from "@polkadot/util";
import { blake2AsHex, blake2AsU8a, cryptoWaitReady } from "@polkadot/util-crypto";
import {
  commitmentOf, uuidBytes, votePayloadV2, trustPayloadV2, userProofHybrid, userProofClassic,
} from "../../relayer/voteCodec.mjs";
import { mldsaKeypairFromUri, mldsaSign } from "../../relayer/mlDsa.mjs";
import { registerPayload } from "../../relayer/registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS, ensurePqExtensionRegistered, signWithOptionalPq,
} from "../../relayer/pqExtension.mjs";

const WS = process.env.CHAIN_WS ?? "ws://127.0.0.1:9945";
const WASM = "/Users/lev2025/Desktop/coali-chain/target/release/wbuild/coali-runtime/coali_runtime.compact.compressed.wasm";
const EXPECTED_HASH = "0x70cb87f6d54ed22b8dac6d392f7f44fb49058a35a056dc9e40d7e16e245625bd";
const CHAIN_TAG = stringToU8a("coali-01");
const CAT0 = [
  "0x5beb6fd5774c409f816b372b727a32d5",
  "0x71a57fe76dca4ad2b9f7d9f3ac680988",
];
const REPORT = process.env.REPORT ?? "/tmp/rehearse-fork-217.json";
const BATCH = 200;
const TEST_DECISIONS = {
  israel3: "aaaaaaaa-bbbb-4ccc-8ddd-000000000217",
  emunify: "aaaaaaaa-bbbb-4ccc-8ddd-000000000218",
  certified: "cdcdcdcd-cdcd-cdcd-cdcd-cdcdcdcdcdcd",
};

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
    if (event.section === "coaliLedger" && event.method === "CatalogBatchSeeded") {
      item.added = event.data[0].toNumber();
    }
    return item;
  });
}

async function apply(tx, signer, label, { allowError } = {}) {
  let lastMiss = null;
  for (let attempt = 1; attempt <= 3; attempt++) {
    const nonce = (await api.rpc.system.accountNextIndex(signer.address)).toNumber();
    const hasPq = api.query.pqKeys?.accountPqKeys
      ? (await api.query.pqKeys.accountPqKeys(signer.address)).isSome
      : false;
    const mldsa = hasPq ? pq[signer.address] ?? null : null;
    if (hasPq && !mldsa) throw new Error(`${label}: ${signer.address} has a PQ key and this script has no matching seed`);
    const { signed } = await signWithOptionalPq(api, tx, signer, { nonce, chainTag: CHAIN_TAG, mldsa });
    const hash = await newBlock([signed.toHex()]);
    await connect();
    const block = await api.rpc.chain.getBlock(hash);
    const included = block.block.extrinsics.some((ex) => ex.hash.toHex() === signed.hash.toHex());
    if (!included) {
      lastMiss = `${label} was not included in ${hash}`;
      const nonceAfter = (await api.rpc.system.accountNextIndex(signer.address)).toNumber();
      if (nonceAfter !== nonce) throw new Error(`${lastMiss}; nonce moved from ${nonce} to ${nonceAfter}`);
      console.error(`${lastMiss}; retry ${attempt}/3`);
      continue;
    }
    const ev = await eventsAt(hash);
    const failed = ev.find((e) => e.method === "ExtrinsicFailed" || (e.sudid && e.sudid !== "ok"));
    const err = failed ? (failed.error || failed.sudid) : null;
    if (err && err !== allowError) throw new Error(`${label} failed: ${err} in ${hash}`);
    if (!ev.some((e) => e.method === "ExtrinsicSuccess" || e.method === "Sudid") && !allowError) {
      throw new Error(`${label} produced no success event in ${hash}: ${ev.map((e) => `${e.section}.${e.method}`).join(",")}`);
    }
    return { hash, events: ev, error: err };
  }
  throw new Error(lastMiss);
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

async function categoryCount() {
  return (await api.query.coaliLedger.categories.keys()).length;
}

async function voteTotals(decisionIds) {
  let voteCount = 0;
  let uncertified = 0;
  let certified = 0;
  let voted = 0;
  let uncertifiedMatch = 0;
  for (const id of decisionIds) {
    const votes = (await api.query.coaliLedger.voteCount(id)).toNumber();
    const u = api.query.coaliLedger.uncertifiedVoteCount
      ? (await api.query.coaliLedger.uncertifiedVoteCount(id)).toNumber()
      : 0;
    const c = api.query.coaliLedger.certifiedVoteCount
      ? (await api.query.coaliLedger.certifiedVoteCount(id)).toNumber()
      : 0;
    voteCount += votes;
    uncertified += u;
    certified += c;
    if (votes > 0) voted += 1;
    if (api.query.coaliLedger.uncertifiedVoteCount && u === votes && c === 0) uncertifiedMatch += 1;
  }
  return { decisions: decisionIds.length, voted, voteCount, uncertified, certified, uncertifiedMatch };
}

async function trustTotals() {
  const edges = await api.query.coaliLedger.trustEdges.keys();
  const uncertifiedEntries = api.query.coaliLedger.uncertifiedCategoryUse
    ? await api.query.coaliLedger.uncertifiedCategoryUse.entries()
    : [];
  const certifiedEntries = api.query.coaliLedger.certifiedCategoryUse
    ? await api.query.coaliLedger.certifiedCategoryUse.entries()
    : [];
  const uncertified = uncertifiedEntries.reduce((n, [, v]) => n + v.toNumber(), 0);
  const certified = certifiedEntries.reduce((n, [, v]) => n + v.toNumber(), 0);
  return { trusts: edges.length, uncertified, certified };
}

function save(report) {
  writeFileSync(REPORT, JSON.stringify(report, null, 2));
}

async function voteTicket(voter, decisionId, nullifier) {
  const nonce = (await api.query.coaliLedger.certifiedVoteTicketNonces(voter.address)).toNumber();
  const expiresAt = Date.now() + 3_600_000;
  const mldsa = pq[alice.address];
  const payload = api.registry
    .createType("(Bytes, [u8;8], Hash, [u8;16], AccountId, [u8;32], u8, bool, bool, u32, u64, [u8;32])", [
      u8aToHex(stringToU8a("zooz/ticket/vote/v2-hybrid")),
      CHAIN_TAG,
      api.genesisHash,
      decisionId,
      voter.address,
      nullifier,
      3,
      true,
      false,
      nonce,
      expiresAt,
      blake2AsU8a(mldsa.publicKey),
    ])
    .toU8a();
  return {
    nullifier: u8aToHex(nullifier),
    level: 3,
    over18: true,
    attester: alice.address,
    countsAsNational: false,
    nonce,
    expiresAt,
    signature: userProofHybrid(alice.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey)),
  };
}

const report = { startedAt: new Date().toISOString() };
await connect();

const wasm = readFileSync(WASM);
const wasmHash = blake2AsHex(wasm, 256);
if (wasmHash !== EXPECTED_HASH) throw new Error(`wasm hash ${wasmHash}`);
report.wasm = { bytes: wasm.length, hash: wasmHash };

const beforeDecisions = await api.query.coaliLedger.decisions.entries();
const beforeIds = beforeDecisions.map(([k]) => k.args[0].toHex());
const beforeTrustKeys = (await api.query.coaliLedger.trustEdges.keys()).map((k) => k.toHex());
report.before = {
  spec: api.runtimeVersion.specVersion.toNumber(),
  block: (await api.rpc.chain.getHeader()).number.toNumber(),
  decisions: beforeDecisions.length,
  decisionIds: beforeIds,
  trusts: beforeTrustKeys.length,
  trustKeys: beforeTrustKeys,
  categories: await categoryCount(),
  hasIdentity: !!api.query.identity,
  sudo: (await api.query.sudo.key()).toString(),
  votes: await voteTotals(beforeIds),
};
if (report.before.spec !== 213) throw new Error(`fork spec ${report.before.spec}`);
if (report.before.decisions < 1) throw new Error(`decisions ${report.before.decisions}`);
if (report.before.trusts !== 34) throw new Error(`trusts ${report.before.trusts}`);
if (report.before.categories !== 36) throw new Error(`categories ${report.before.categories}`);
if (report.before.votes.voteCount < 1) throw new Error(`votes ${report.before.votes.voteCount}`);
save(report);

await provider.send("dev_setStorage", [{ Sudo: { Key: alice.address } }]);
await newBlock();
await connect();
await provider.send("dev_setStorage", [{
  System: { Account: [[[alice.address], { providers: 1, data: { free: "100000000000000" } }]] },
}]);
await newBlock();
await connect();

const setCodeTx = api.tx.sudo.sudoUncheckedWeight(
  api.tx.system.setCode(u8aToHex(wasm)),
  { refTime: 0, proofSize: 0 },
);
const setCodeResult = await apply(setCodeTx, alice, "setCode 217");
report.setCode = {
  hash: setCodeResult.hash,
  spec: api.runtimeVersion.specVersion.toNumber(),
  events: setCodeResult.events.map((e) => `${e.section}.${e.method}`),
};
save(report);

const migrationHash = await newBlock();
await connect();
const sampleDecision = report.before.decisionIds[0];
report.migration = {
  hash: migrationHash,
  spec: api.runtimeVersion.specVersion.toNumber(),
  block: (await api.rpc.chain.getHeader()).number.toNumber(),
  categories: await categoryCount(),
  decisions: (await api.query.coaliLedger.decisions.keys()).length,
  trusts: (await api.query.coaliLedger.trustEdges.keys()).length,
  hasIdentity: !!api.query.identity,
  hasCertifiedVote: !!api.tx.coaliLedger.recordCertifiedVote,
  hasChangeEndsAt: !!api.tx.coaliLedger.changeEndsAt,
  hasEraseKyc: !!api.tx.identity?.eraseKyc,
  attestArgs: api.tx.identity.attestKyc.meta.args.map((a) => a.name.toString()),
  codeHash: blake2AsHex((await api.rpc.state.getStorage("0x3a636f6465")).unwrap(), 256),
  sampleVoteCount: (await api.query.coaliLedger.voteCount(sampleDecision)).toNumber(),
  sampleUncertified: (await api.query.coaliLedger.uncertifiedVoteCount(sampleDecision)).toNumber(),
  sampleCertified: (await api.query.coaliLedger.certifiedVoteCount(sampleDecision)).toNumber(),
  votes: await voteTotals(report.before.decisionIds),
  trustCounts: await trustTotals(),
};
if (report.migration.spec !== 217) throw new Error(`upgrade spec ${report.migration.spec}`);
if (report.migration.categories !== 36) throw new Error(`catalog inserted during upgrade: ${report.migration.categories}`);
if (report.migration.codeHash !== EXPECTED_HASH) throw new Error(`:code ${report.migration.codeHash}`);
if (report.migration.decisions !== report.before.decisions) throw new Error(`migration decisions ${report.migration.decisions}`);
if (report.migration.trusts !== 34) throw new Error(`migration trusts ${report.migration.trusts}`);
if (report.migration.sampleCertified !== 0) throw new Error("certified count not empty after migration");
if (report.migration.sampleUncertified !== report.migration.sampleVoteCount) {
  throw new Error("existing votes did not enter the uncertified count");
}
if (report.migration.votes.voteCount !== report.before.votes.voteCount) throw new Error(`migration voteCount ${report.migration.votes.voteCount}`);
if (report.migration.votes.uncertified !== report.before.votes.voteCount) throw new Error(`migration uncertified votes ${report.migration.votes.uncertified}`);
if (report.migration.votes.certified !== 0) throw new Error(`migration certified votes ${report.migration.votes.certified}`);
if (report.migration.votes.uncertifiedMatch !== report.before.decisions) throw new Error("not every original decision migrated into the uncertified count");
if (report.migration.trustCounts.uncertified !== 34) throw new Error(`migration uncertified trusts ${report.migration.trustCounts.uncertified}`);
if (report.migration.trustCounts.certified !== 0) throw new Error(`migration certified trusts ${report.migration.trustCounts.certified}`);
save(report);

const batches = [];
while ((await categoryCount()) < 6977) {
  const beforeCount = await categoryCount();
  const tx = api.tx.sudo.sudo(api.tx.coaliLedger.seedCatalogBatch(BATCH));
  const result = await apply(tx, alice, `seedCatalogBatch ${BATCH}`);
  const seeded = result.events.find((e) => e.method === "CatalogBatchSeeded");
  const afterCount = await categoryCount();
  batches.push({
    beforeCount,
    afterCount,
    added: afterCount - beforeCount,
    eventAdded: seeded?.added ?? null,
    hash: result.hash,
  });
  report.batches = batches;
  save(report);
  console.error(`batch ${batches.length}: ${beforeCount} -> ${afterCount}`);
  if (afterCount === beforeCount) throw new Error("batch added nothing");
}
if (batches.length !== 35) throw new Error(`expected 35 lots, got ${batches.length}`);

await provider.send("dev_setStorage", [{
  System: {
    Account: [
      [[bob.address], { providers: 1, data: { free: "1000000000000" } }],
      [[charlie.address], { providers: 1, data: { free: "1000000000000" } }],
    ],
  },
}]);
await newBlock();
await connect();

// Register stand-in PQ keys while Alice/Bob/Charlie are not yet attesters.
await registerPq(alice, "alice");
await registerPq(bob, "bob");
await registerPq(charlie, "charlie");

if (!(await api.query.coaliLedger.attesters(bob.address)).isSome) {
  await apply(api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(bob.address)), alice, "addAttester bob");
}
if (!(await api.query.coaliLedger.attesters(charlie.address)).isSome) {
  await apply(api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(charlie.address)), alice, "addAttester charlie");
}
if (!(await api.query.proofOfTrust.identityAttesters(alice.address)).isSome) {
  await apply(api.tx.sudo.sudo(api.tx.proofOfTrust.addIdentityAttester(alice.address)), alice, "addIdentityAttester");
}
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
  const created = await api.query.coaliLedger.decisions(id);
  if (created.isNone) throw new Error(`${label} decision was not created`);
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
    decision: id,
    category,
    voteCount: (await api.query.coaliLedger.voteCount(id)).toNumber(),
    uncertifiedVotes: (await api.query.coaliLedger.uncertifiedVoteCount(id)).toNumber(),
    certifiedVotes: (await api.query.coaliLedger.certifiedVoteCount(id)).toNumber(),
    endDateLocked: locked.error === "coaliLedger.EndDateLocked",
    trustRecorded: (await api.query.coaliLedger.trustEdges(truster.address, trusted.address, category)).isSome,
    uncertifiedTrusts: (await api.query.coaliLedger.uncertifiedCategoryUse(category)).toNumber(),
    registeredBy: decision.unwrap().registeredBy.toString(),
  };
}

report.standinReplays = [];
report.standinReplays.push(await replay("israel3", bob, TEST_DECISIONS.israel3, 7));
report.standinReplays.push(await replay("emunify", charlie, TEST_DECISIONS.emunify, 19));
save(report);

const kyc = keyring.addFromUri("//fork217//kyc");
await provider.send("dev_setStorage", [{
  System: { Account: [[[kyc.address], { providers: 1, data: { free: "1000000000000" } }]] },
}]);
await newBlock();
await connect();
const expiresAt = Date.now() + 86_400_000;
await apply(api.tx.identity.attestKyc(kyc.address, 3, true, expiresAt), alice, "attestKyc");
report.kycWritten = (await api.query.identity.kycAttestations(kyc.address)).toJSON();
if (!report.kycWritten?.length) throw new Error("KYC missing");
if (JSON.stringify(report.kycWritten).includes("country")) throw new Error("KYC still has a country field");

const certDecision = "0x" + "cd".repeat(16);
const certContent = u8aToHex(stringToU8a(JSON.stringify({
  options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }],
  question: "certified 217?",
})));
await apply(
  api.tx.coaliLedger.registerDecision(certDecision, certContent, 21, Date.now() + 2 * 3600_000, 10),
  bob,
  "certified registerDecision",
);
if ((await api.query.coaliLedger.decisions(certDecision)).isNone) {
  throw new Error("certified test decision was not created");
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
    await voteTicket(certifiedVoter, certDecision, nullifier),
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
    await voteTicket(second, certDecision, nullifier),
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
const afterIds = decisions.map(([k]) => k.args[0].toHex());
const afterIdSet = new Set(afterIds);
const missingOriginals = report.before.decisionIds.filter((id) => !afterIdSet.has(id));
const testDecisionIds = afterIds.filter((id) => !report.before.decisionIds.includes(id));
const afterTrustKeys = (await api.query.coaliLedger.trustEdges.keys()).map((k) => k.toHex());
const testTrustKeys = afterTrustKeys.filter((k) => !report.before.trustKeys.includes(k));
report.final = {
  spec: api.runtimeVersion.specVersion.toNumber(),
  decisions: decisions.length,
  originalDecisionsKept: report.before.decisions - missingOriginals.length,
  missingOriginals,
  testDecisions: testDecisionIds,
  trusts: afterTrustKeys.length,
  originalTrusts: report.before.trusts,
  testTrusts: testTrustKeys.length,
  categories: await categoryCount(),
  lots: batches.length,
  originalVotes: await voteTotals(report.before.decisionIds),
  allVotes: await voteTotals(afterIds),
  trustCounts: await trustTotals(),
  cat0: CAT0.map((id) => ({ id, present: afterIdSet.has(id) })),
};
if (report.final.originalDecisionsKept !== report.before.decisions) throw new Error("original decisions missing");
if (report.final.originalVotes.voteCount !== report.before.votes.voteCount) throw new Error("original votes changed");
if (report.final.originalVotes.uncertified !== report.before.votes.voteCount) throw new Error("original votes left the uncertified count");
if (report.final.originalVotes.certified !== 0) throw new Error("original votes entered the certified count");
report.finishedAt = new Date().toISOString();
save(report);
console.log(JSON.stringify({
  before: { ...report.before, decisionIds: report.before.decisions, trustKeys: report.before.trusts },
  setCode: report.setCode,
  migration: report.migration,
  lots: report.batches.length,
  electorate: report.electorate,
  standinReplays: report.standinReplays,
  certified: report.certified,
  kycWritten: report.kycWritten,
  kycAfterErase: report.kycAfterErase,
  final: report.final,
}, null, 2));
await api.disconnect();
