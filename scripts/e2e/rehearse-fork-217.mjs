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

const WS = process.env.CHAIN_WS ?? "ws://127.0.0.1:9947";
const WASM = process.env.WASM ?? "/Users/lev2025/Desktop/coali-chain/target/release/wbuild/coali-runtime/coali_runtime.compact.compressed.wasm";
const EXPECTED_HASH = process.env.EXPECTED_HASH ?? "0xfa4b4f5eaf649a8132e9441f41b5c7075a3d2e5c504a62b85d949e9b2f045f7d";
const UNIT = 1_000_000_000n;
const DEPOSIT = 100n * UNIT;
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
const dave = keyring.addFromUri("//Dave");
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
    const three = api.query.coaliLedger.threeVVoteCount
      ? (await api.query.coaliLedger.threeVVoteCount(id)).toNumber()
      : 0;
    voteCount += votes;
    certified += three;
    uncertified += votes - three;
    if (votes > 0) voted += 1;
    if (api.query.coaliLedger.threeVVoteCount && three === 0) uncertifiedMatch += 1;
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

function reservedOf(account) {
  return api.query.system.account(account.address).then((info) => BigInt(info.data.reserved.toString()));
}

async function chainNow() {
  return (await api.query.timestamp.now()).toNumber();
}

async function consent(appId, owner, attester) {
  const nonce = (await api.query.identity.attesterConsentNonce(attester.address)).toNumber();
  const expiresAt = (await chainNow()) + 3_600_000;
  const payload = api.registry
    .createType("(Bytes, [u8;8], u32, AccountId, u32, u64)", [
      u8aToHex(stringToU8a("zooz/identity/attester/v2")),
      CHAIN_TAG,
      appId,
      owner.address,
      nonce,
      expiresAt,
    ])
    .toU8a();
  return { expiresAt, signature: { Sr25519: u8aToHex(attester.sign(payload)) } };
}

async function voteTicket(voter, decisionId, nullifier, expiresAt) {
  if (expiresAt === undefined) expiresAt = (await chainNow()) + 3_600_000;
  const nonce = (await api.query.coaliLedger.certifiedVoteTicketNonces(voter.address)).toNumber();
  const mldsa = pq[alice.address];
  const payload = api.registry
    .createType("(Bytes, [u8;8], Hash, [u8;16], AccountId, [u8;32], u8, bool, bool, u32, u32, u64, [u8;32])", [
      u8aToHex(stringToU8a("zooz/ticket/vote/v2-hybrid")),
      CHAIN_TAG,
      api.genesisHash,
      decisionId,
      voter.address,
      nullifier,
      3,
      true,
      false,
      1,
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
    gatewayId: 1,
    nonce,
    expiresAt,
    signature: userProofHybrid(alice.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey)),
  };
}

const report = { startedAt: new Date().toISOString() };
await connect();

const wasm = readFileSync(WASM);
const wasmHash = blake2AsHex(wasm, 256);
if (!EXPECTED_HASH) throw new Error("EXPECTED_HASH is required");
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
  hasCloseApp: !!api.tx.identity?.closeApp,
  hasSetAppDeposit: !!api.tx.identity?.setAppDeposit,
  attestArgs: api.tx.identity.attestKyc.meta.args.map((a) => a.name.toString()),
  codeHash: blake2AsHex((await api.rpc.state.getStorage("0x3a636f6465")).unwrap(), 256),
  sampleVoteCount: (await api.query.coaliLedger.voteCount(sampleDecision)).toNumber(),
  sampleThreeV: api.query.coaliLedger.threeVVoteCount
    ? (await api.query.coaliLedger.threeVVoteCount(sampleDecision)).toNumber()
    : 0,
  votes: await voteTotals(report.before.decisionIds),
  trustCounts: await trustTotals(),
};
if (report.migration.spec !== 217) throw new Error(`upgrade spec ${report.migration.spec}`);
if (!report.migration.hasCloseApp) throw new Error("closeApp missing");
if (!report.migration.hasSetAppDeposit) throw new Error("setAppDeposit missing");
if (report.migration.categories !== 36) throw new Error(`catalog inserted during upgrade: ${report.migration.categories}`);
if (report.migration.codeHash !== EXPECTED_HASH) throw new Error(`:code ${report.migration.codeHash}`);
if (report.migration.decisions !== report.before.decisions) throw new Error(`migration decisions ${report.migration.decisions}`);
if (report.migration.trusts !== 34) throw new Error(`migration trusts ${report.migration.trusts}`);
if (report.migration.sampleThreeV !== 0) throw new Error("3 V count not empty after migration");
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
      [[dave.address], { providers: 1, data: { free: "1000000000000" } }],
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
if (api.tx.identity?.approveKycGateway && (await api.query.identity.kycGateways(1)).isNone) {
  await apply(
    api.tx.sudo.sudo(api.tx.identity.approveKycGateway(1, alice.address, "ZOOZ", 1)),
    alice,
    "approveKycGateway",
  );
}
if (api.tx.identity?.certifyAppPersonSign) {
  const now = await chainNow();
  await apply(
    api.tx.sudo.sudo(api.tx.identity.certifyAppPersonSign(bob.address, "fork-217", now, now)),
    alice,
    "certify bob person-sign",
  );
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
  const endsAt = (await chainNow()) + 2 * 3600_000;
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
    threeVVotes: api.query.coaliLedger.threeVVoteCount
      ? (await api.query.coaliLedger.threeVVoteCount(id)).toNumber()
      : 0,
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
const expiresAt = (await chainNow()) + 86_400_000;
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
  api.tx.coaliLedger.registerDecision(certDecision, certContent, 21, (await chainNow()) + 2 * 3600_000, 10),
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
  threeVVotes: (await api.query.coaliLedger.threeVVoteCount(certDecision)).toNumber(),
  voteCount: (await api.query.coaliLedger.voteCount(certDecision)).toNumber(),
  secondRefused: refused.error,
};
if (report.certified.voteCount !== 1) throw new Error("certified vote count");
if (report.certified.threeVVotes !== 1) throw new Error("certified vote did not enter the 3 V count");
if (report.certified.secondRefused !== "coaliLedger.NullifierUsed") throw new Error("second vote not refused");

const expiredVoter = keyring.addFromUri("//fork217//expired");
const expiredCommitment = "0x" + "44".repeat(32);
const expiredPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    certDecision,
    expiredVoter.address,
    expiredCommitment,
    0,
  ])
  .toU8a();
const expired = await apply(
  api.tx.coaliLedger.recordCertifiedVote(
    certDecision,
    expiredVoter.address,
    expiredCommitment,
    "Direct",
    userProofClassic(expiredVoter.sign(expiredPayload)),
    await voteTicket(expiredVoter, certDecision, new Uint8Array(32).fill(8), await chainNow()),
  ),
  bob,
  "expired certified vote",
  { allowError: "coaliLedger.BadTicketExpiry" },
);
report.expiredTicket = {
  refused: expired.error,
  voteCount: (await api.query.coaliLedger.voteCount(certDecision)).toNumber(),
};
if (report.expiredTicket.refused !== "coaliLedger.BadTicketExpiry") {
  throw new Error(`expired ticket not refused: ${report.expiredTicket.refused}`);
}
if (report.expiredTicket.voteCount !== 1) throw new Error("expired ticket changed the vote count");

const cautionAttester = keyring.addFromUri("//fork217//caution-attester");
await provider.send("dev_setStorage", [{
  System: {
    Account: [
      [[cautionAttester.address], { providers: 1, data: { free: "1000000000000" } }],
    ],
  },
}]);
await newBlock();
await connect();
await apply(api.tx.identity.registerApp("CautionApp"), dave, "register caution app");
const cautionAppId = (await api.query.identity.nextAppId()).toNumber() - 1;
const reservedAfterRegister = await reservedOf(dave);
if (reservedAfterRegister !== DEPOSIT) {
  throw new Error(`caution not held after register: reserved ${reservedAfterRegister}`);
}
const cautionConsent = await consent(cautionAppId, dave, cautionAttester);
await apply(
  api.tx.identity.setAppAttester(cautionAppId, cautionAttester.address, cautionConsent.expiresAt, cautionConsent.signature),
  dave,
  "bind caution attester",
);
await apply(
  api.tx.sudo.sudo(api.tx.identity.setAppStatus(cautionAppId, "Approved")),
  alice,
  "approve caution app",
);
await apply(
  api.tx.sudo.sudo(api.tx.identity.setAppIdentityAttesterApproved(cautionAppId, true)),
  alice,
  "approve caution identity attester",
);
const reservedAfterCert = await reservedOf(dave);
const cautionApp = (await api.query.identity.apps(cautionAppId)).unwrap();
report.caution = {
  appId: cautionAppId,
  reservedAfterRegister: reservedAfterRegister.toString(),
  reservedAfterCertification: reservedAfterCert.toString(),
  identityAttesterApproved: cautionApp.identityAttesterApproved.isTrue,
  status: cautionApp.status.toString(),
};
if (reservedAfterCert !== DEPOSIT) {
  throw new Error(`caution released after certification: reserved ${reservedAfterCert}`);
}
if (!report.caution.identityAttesterApproved) throw new Error("caution app not certified");

const kyc8 = keyring.addFromUri("//fork217//kyc8");
const spamOwners = [];
const spamAttesters = [];
for (let i = 0; i < 8; i++) {
  spamOwners.push(keyring.addFromUri(`//fork217//open-owner-${i}`));
  spamAttesters.push(keyring.addFromUri(`//fork217//open-attester-${i}`));
}
const ninthOwner = keyring.addFromUri("//fork217//open-owner-9");
const ninthAttester = keyring.addFromUri("//fork217//open-attester-9");
await provider.send("dev_setStorage", [{
  System: {
    Account: [
      [[kyc8.address], { providers: 1, data: { free: "1000000000000" } }],
      ...spamOwners.map((k) => [[k.address], { providers: 1, data: { free: "1000000000000" } }]),
      ...spamAttesters.map((k) => [[k.address], { providers: 1, data: { free: "1000000000000" } }]),
      [[ninthOwner.address], { providers: 1, data: { free: "1000000000000" } }],
      [[ninthAttester.address], { providers: 1, data: { free: "1000000000000" } }],
    ],
  },
}]);
await newBlock();
await connect();
const kycExpiresAt = (await chainNow()) + 86_400_000;
for (let i = 0; i < 8; i++) {
  await apply(api.tx.identity.registerApp(`Open${i}`), spamOwners[i], `register open ${i}`);
  const appId = (await api.query.identity.nextAppId()).toNumber() - 1;
  const spamConsent = await consent(appId, spamOwners[i], spamAttesters[i]);
  await apply(
    api.tx.identity.setAppAttester(appId, spamAttesters[i].address, spamConsent.expiresAt, spamConsent.signature),
    spamOwners[i],
    `bind open ${i}`,
  );
  await apply(
    api.tx.identity.attestKyc(kyc8.address, 1, true, kycExpiresAt),
    spamAttesters[i],
    `uncertified ${i}`,
  );
}
await apply(api.tx.identity.registerApp("Open9"), ninthOwner, "register open 9");
const ninthAppId = (await api.query.identity.nextAppId()).toNumber() - 1;
const ninthConsent = await consent(ninthAppId, ninthOwner, ninthAttester);
await apply(
  api.tx.identity.setAppAttester(ninthAppId, ninthAttester.address, ninthConsent.expiresAt, ninthConsent.signature),
  ninthOwner,
  "bind open 9",
);
const ninth = await apply(
  api.tx.identity.attestKyc(kyc8.address, 1, true, kycExpiresAt),
  ninthAttester,
  "uncertified 9",
  { allowError: "identity.TooManyUncertifiedAttestations" },
);
if (ninth.error !== "identity.TooManyUncertifiedAttestations") {
  throw new Error(`ninth uncertified KYC was not refused: ${ninth.error}`);
}
await apply(api.tx.identity.attestKyc(kyc8.address, 3, true, kycExpiresAt), alice, "certified KYC");
const kyc8List = await api.query.identity.kycAttestations(kyc8.address);
report.kycSlots = {
  count: kyc8List.length,
  uncertified: kyc8List.filter((record) => record.certifiedZooz.isFalse).length,
  lastCertified: kyc8List[kyc8List.length - 1].certifiedZooz.isTrue,
  ninthRefused: ninth.error,
};
if (report.kycSlots.count !== 9) throw new Error(`kyc count ${report.kycSlots.count}`);
if (report.kycSlots.uncertified !== 8) throw new Error(`uncertified slots ${report.kycSlots.uncertified}`);
if (!report.kycSlots.lastCertified) throw new Error("certified KYC missing after uncertified fill");

await apply(api.tx.identity.closeApp(cautionAppId), dave, "close caution app");
const reservedAfterClose = await reservedOf(dave);
report.caution.reservedAfterClose = reservedAfterClose.toString();
report.caution.closed = (await api.query.identity.apps(cautionAppId)).isNone;
if (reservedAfterClose !== 0n) {
  throw new Error(`caution not refunded on close: reserved ${reservedAfterClose}`);
}
if (!report.caution.closed) throw new Error("caution app still present after close");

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
  expiredTicket: report.expiredTicket,
  caution: report.caution,
  kycSlots: report.kycSlots,
  kycWritten: report.kycWritten,
  kycAfterErase: report.kycAfterErase,
  final: report.final,
}, null, 2));
await api.disconnect();
