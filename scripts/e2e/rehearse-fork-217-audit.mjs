// Fork-only 213→217 rehearsal after the runtime 217 security audit. No testnet write.
import { readFileSync, writeFileSync } from "node:fs";
import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { u8aToHex, stringToU8a } from "@polkadot/util";
import { blake2AsHex, cryptoWaitReady } from "@polkadot/util-crypto";
import { mldsaKeypairFromUri, mldsaSign } from "../../relayer/mlDsa.mjs";
import { registerPayload } from "../../relayer/registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS, ensurePqExtensionRegistered, signWithOptionalPq,
} from "../../relayer/pqExtension.mjs";

const WS = process.env.CHAIN_WS ?? "ws://127.0.0.1:9946";
const WASM = process.env.WASM ?? "/Users/lev2025/Desktop/coali-chain/target/release/wbuild/coali-runtime/coali_runtime.compact.compressed.wasm";
const EXPECTED_HASH = process.env.EXPECTED_HASH;
const REPORT = process.env.REPORT ?? "/tmp/rehearse-fork-217-audit.json";
const UNIT = 1_000_000_000n;
const DEPOSIT = 100n * UNIT;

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
  [dave.address]: mldsaKeypairFromUri("//Dave//217//pq"),
};
const CHAIN_TAG = stringToU8a("coali-01");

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
    const nonceAfter = (await api.rpc.system.accountNextIndex(signer.address)).toNumber();
    if (!included && nonceAfter === nonce) {
      lastMiss = `${label} was not included in ${hash}`;
      console.error(`${lastMiss}; retry ${attempt}/3`);
      continue;
    }
    const ev = await eventsAt(hash);
    const failed = ev.find((e) => e.method === "ExtrinsicFailed" || (e.sudid && e.sudid !== "ok"));
    const err = failed ? (failed.error || failed.sudid) : null;
    if (err && err !== allowError) throw new Error(`${label} failed: ${err} in ${hash}`);
    if (!err && !ev.some((e) => e.method === "ExtrinsicSuccess" || e.method === "Sudid") && !allowError) {
      throw new Error(`${label} produced no success event in ${hash}`);
    }
    return { hash, events: ev, error: err };
  }
  throw new Error(lastMiss);
}

function reservedOf(account) {
  return api.query.system.account(account.address).then((info) => BigInt(info.data.reserved.toString()));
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

function consent(appId, owner, attester) {
  const payload = api.registry
    .createType("(Bytes, [u8;8], u32, AccountId)", [
      u8aToHex(stringToU8a("zooz/identity/attester/v1")),
      CHAIN_TAG,
      appId,
      owner.address,
    ])
    .toU8a();
  return { Sr25519: u8aToHex(attester.sign(payload)) };
}

const report = { startedAt: new Date().toISOString() };
await connect();

const wasm = readFileSync(WASM);
const wasmHash = blake2AsHex(wasm, 256);
if (EXPECTED_HASH && wasmHash !== EXPECTED_HASH) throw new Error(`wasm hash ${wasmHash}`);
report.wasm = { bytes: wasm.length, hash: wasmHash };

const beforeIds = (await api.query.coaliLedger.decisions.keys()).map((k) => k.args[0].toHex());
let voteCount = 0;
for (const id of beforeIds) voteCount += (await api.query.coaliLedger.voteCount(id)).toNumber();
report.before = {
  spec: api.runtimeVersion.specVersion.toNumber(),
  block: (await api.rpc.chain.getHeader()).number.toNumber(),
  decisions: beforeIds.length,
  votes: voteCount,
  trusts: (await api.query.coaliLedger.trustEdges.keys()).length,
  categories: (await api.query.coaliLedger.categories.keys()).length,
  hasIdentity: !!api.query.identity,
};
if (report.before.spec !== 213) throw new Error(`fork spec ${report.before.spec}`);
if (report.before.hasIdentity) throw new Error("213 fork already has identity");

await provider.send("dev_setStorage", [{ Sudo: { Key: alice.address } }]);
await newBlock();
await connect();

const funded = [alice, bob, charlie, dave];
const spamOwners = [];
const spamAttesters = [];
for (let i = 0; i < 8; i++) {
  spamOwners.push(keyring.addFromUri(`//AuditOwner${i}`));
  spamAttesters.push(keyring.addFromUri(`//AuditAttester${i}`));
}
await provider.send("dev_setStorage", [{
  System: {
    Account: [
      ...funded.map((k) => [[k.address], { providers: 1, data: { free: "100000000000000" } }]),
      ...spamOwners.map((k) => [[k.address], { providers: 1, data: { free: "1000000000000" } }]),
      ...spamAttesters.map((k) => [[k.address], { providers: 1, data: { free: "1000000000000" } }]),
    ],
  },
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
};
if (report.setCode.spec !== 217) throw new Error(`upgrade spec ${report.setCode.spec}`);

const migrationHash = await newBlock();
await connect();
let uncertified = 0;
let certified = 0;
let migratedVotes = 0;
for (const id of beforeIds) {
  const votes = (await api.query.coaliLedger.voteCount(id)).toNumber();
  migratedVotes += votes;
  uncertified += (await api.query.coaliLedger.uncertifiedVoteCount(id)).toNumber();
  certified += (await api.query.coaliLedger.certifiedVoteCount(id)).toNumber();
}
report.migration = {
  hash: migrationHash,
  spec: api.runtimeVersion.specVersion.toNumber(),
  hasIdentity: !!api.query.identity,
  hasCloseApp: !!api.tx.identity?.closeApp,
  hasRelease: !!api.tx.identity?.releaseAppAttester,
  hasPurge: !!api.tx.identity?.purgeSuspendedKyc,
  categories: (await api.query.coaliLedger.categories.keys()).length,
  votes: migratedVotes,
  uncertified,
  certified,
  codeHash: blake2AsHex((await api.rpc.state.getStorage("0x3a636f6465")).unwrap(), 256),
};
if (!report.migration.hasIdentity) throw new Error("identity missing after setCode");
if (!report.migration.hasCloseApp) throw new Error("closeApp missing");
if (!report.migration.hasRelease) throw new Error("releaseAppAttester missing");
if (!report.migration.hasPurge) throw new Error("purgeSuspendedKyc missing");
if (report.migration.codeHash !== wasmHash) throw new Error(`:code ${report.migration.codeHash}`);
if (report.migration.categories !== 36) throw new Error(`catalog inserted during upgrade: ${report.migration.categories}`);
if (report.migration.votes !== report.before.votes) throw new Error("vote count changed in migration");
if (report.migration.uncertified !== report.before.votes) throw new Error("existing votes did not enter uncertified");
if (report.migration.certified !== 0) throw new Error("certified count not empty after migration");

await registerPq(alice, "alice");
await registerPq(bob, "bob");
await registerPq(charlie, "charlie");
await registerPq(dave, "dave");
await apply(api.tx.sudo.sudo(api.tx.proofOfTrust.addIdentityAttester(alice.address)), alice, "addIdentityAttester");

const squat = await apply(
  api.tx.identity.registerApp("SpamApp"),
  charlie,
  "registerApp",
);
report.registerApp = { hash: squat.hash };
const charlieReserved = await reservedOf(charlie);
if (charlieReserved !== DEPOSIT) {
  throw new Error(`deposit not held: reserved ${charlieReserved}`);
}
const missingConsent = await apply(
  api.tx.identity.setAppAttester(0, dave.address, { Sr25519: u8aToHex(charlie.sign(new Uint8Array([1]))) }),
  charlie,
  "setAppAttester without consent",
  { allowError: "identity.BadAttesterSignature" },
);
if (missingConsent.error !== "identity.BadAttesterSignature") {
  throw new Error(`missing consent was not refused: ${missingConsent.error}`);
}
await apply(
  api.tx.identity.setAppAttester(0, dave.address, consent(0, charlie, dave)),
  charlie,
  "setAppAttester",
);

const expiresAt = Date.now() + 86_400_000;
for (let i = 0; i < 8; i++) {
  await apply(api.tx.identity.registerApp(`Open${i}`), spamOwners[i], `register open ${i}`);
  const appId = i + 1;
  await apply(
    api.tx.identity.setAppAttester(appId, spamAttesters[i].address, consent(appId, spamOwners[i], spamAttesters[i])),
    spamOwners[i],
    `bind open ${i}`,
  );
  await apply(
    api.tx.identity.attestKyc(bob.address, 1, true, expiresAt),
    spamAttesters[i],
    `uncertified ${i}`,
  );
}
const ninthOwner = keyring.addFromUri("//AuditOwner9");
const ninthAttester = keyring.addFromUri("//AuditAttester9");
await provider.send("dev_setStorage", [{
  System: {
    Account: [
      [[ninthOwner.address], { providers: 1, data: { free: "1000000000000" } }],
      [[ninthAttester.address], { providers: 1, data: { free: "1000000000000" } }],
    ],
  },
}]);
await newBlock();
await connect();
await apply(api.tx.identity.registerApp("Open9"), ninthOwner, "register open 9");
await apply(
  api.tx.identity.setAppAttester(9, ninthAttester.address, consent(9, ninthOwner, ninthAttester)),
  ninthOwner,
  "bind open 9",
);
const ninth = await apply(
  api.tx.identity.attestKyc(bob.address, 1, true, expiresAt),
  ninthAttester,
  "uncertified 9",
  { allowError: "identity.TooManyUncertifiedAttestations" },
);
if (ninth.error !== "identity.TooManyUncertifiedAttestations") {
  throw new Error(`ninth uncertified KYC was not refused: ${ninth.error}`);
}
await apply(api.tx.identity.attestKyc(bob.address, 3, true, expiresAt), alice, "certified KYC");
const kycList = await api.query.identity.kycAttestations(bob.address);
report.kyc = {
  count: kycList.length,
  lastCertified: kycList[kycList.length - 1].certifiedZooz.isTrue,
  lastId: kycList[kycList.length - 1].attestationId.toNumber(),
};
if (report.kyc.count !== 9) throw new Error(`kyc count ${report.kyc.count}`);
if (!report.kyc.lastCertified) throw new Error("certified KYC missing after uncertified fill");

await apply(api.tx.identity.eraseKyc(), bob, "eraseKyc");
const nextId = (await api.query.identity.nextAttestationId(bob.address)).toNumber();
await apply(api.tx.identity.attestKyc(bob.address, 2, true, expiresAt), alice, "kyc after erase");
const afterErase = await api.query.identity.kycAttestations(bob.address);
report.erase = {
  nextIdAfterErase: nextId,
  rewrittenId: afterErase[0].attestationId.toNumber(),
};
if (nextId !== 9) throw new Error(`attestation counter reset: ${nextId}`);
if (report.erase.rewrittenId !== 9) throw new Error(`rewritten id ${report.erase.rewrittenId}`);

await apply(api.tx.identity.closeApp(0), charlie, "closeApp");
const charlieReservedAfterClose = await reservedOf(charlie);
report.deposit = {
  reservedAfterRegister: charlieReserved.toString(),
  reservedAfterClose: charlieReservedAfterClose.toString(),
};
if (charlieReservedAfterClose !== 0n) {
  throw new Error(`deposit not refunded: reserved ${charlieReservedAfterClose}`);
}

const batch = await apply(api.tx.sudo.sudo(api.tx.coaliLedger.seedCatalogBatch(200)), alice, "seedCatalogBatch 200");
report.catalog = {
  hash: batch.hash,
  categories: (await api.query.coaliLedger.categories.keys()).length,
};
if (report.catalog.categories <= 36) throw new Error("catalog batch added nothing");

report.finishedAt = new Date().toISOString();
report.ok = true;
writeFileSync(REPORT, JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));
await api.disconnect();
