#!/usr/bin/env node
// Rehearsal of the 209 → 211 upgrade on a local node started on the live 209 runtime
// (scripts/e2e/old-runtime-spec.mjs), then the PQ deploy order from docs/pq/DEPLOY-ORDER.md:
//
//   1. sudo setCode → 211 (pallet-pq-keys + CheckPqSignature; flags stay false)
//   2. Relayer-style path: hybrid UserProof vote (CheckPq = None while attester unregistered)
//   3. Attester register_pq_key (CheckPq = None), then a PQ-signed extrinsic
//   4. Registered-wallet transfer with CheckPqSignature
//   5. Root: set_hybrid_required(true), then set_attester_pq_required(true)
//
// Prerequisite — start a local node on 209. Prefer `--chain dev` (single Aura
// authority) so Alice alone can author and finalize; the `local` 3-authority
// preset stalls finality and is heavy for setCode on a laptop:
//   coali-node build-spec --chain dev --raw > /tmp/coali-dev-raw.json
//   node old-runtime-spec.mjs /tmp/coali-dev-raw.json /tmp/coali-dev-209.json
//   coali-node --chain /tmp/coali-dev-209.json --alice --validator --force-authoring \
//     --tmp --rpc-port 9944 --rpc-cors all --rpc-max-request-size 100
//
// Usage: node rehearse-211.mjs <runtime-211.compact.compressed.wasm> [ws://127.0.0.1:9944]

import { readFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { stringToU8a, u8aToHex, hexToU8a } from "@polkadot/util";
import { blake2AsU8a, cryptoWaitReady } from "@polkadot/util-crypto";
import { mldsaKeypairFromUri, mldsaKeypairFromSeed, mldsaSign } from "../../relayer/mlDsa.mjs";
import {
  commitmentOf,
  votePayloadV2,
  userProofHybrid,
  userProofClassic,
  votePayload,
} from "../../relayer/voteCodec.mjs";
import { registerPayload } from "../../relayer/registerPayload.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS,
  ensurePqExtensionRegistered,
  hasRegisteredPqKey,
  signWithOptionalPq,
} from "../../relayer/pqExtension.mjs";

const [wasmPath, ws = "ws://127.0.0.1:9944"] = process.argv.slice(2);
if (!wasmPath) {
  console.error("usage: node rehearse-211.mjs <runtime-211.compact.compressed.wasm> [ws]");
  process.exit(1);
}

const CHAIN_TAG = stringToU8a("coali-01");
const MASTER = "//Alice";
const WALLET_SEED = `0x${"ab".repeat(32)}`;

await cryptoWaitReady();
const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const alice = keyring.addFromUri("//Alice");
const bob = keyring.addFromUri("//Bob");
const wallet = keyring.addFromUri(WALLET_SEED);

const ok = (cond, msg) => {
  if (!cond) throw new Error(`FAIL - ${msg}`);
  console.log(`ok - ${msg}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function connect(specMin = null) {
  const api = await ApiPromise.create({
    provider: new WsProvider(ws),
    noInitWarn: true,
    signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
  });
  if (specMin != null && api.runtimeVersion.specVersion.toNumber() >= 211) {
    ensurePqExtensionRegistered(api);
  }
  return api;
}

function send(api, tx, signer = alice) {
  return new Promise((resolve, reject) => {
    tx.signAndSend(signer, ({ status, dispatchError, events }) => {
      const name = (e) => {
        const m = e.isModule ? api.registry.findMetaError(e.asModule) : null;
        return m ? `${m.section}.${m.name}` : e.toString();
      };
      if (dispatchError) return resolve(name(dispatchError));
      const sudid = events?.find((e) => e.event.section === "sudo" && e.event.method === "Sudid")
        ?.event.data[0];
      if (sudid?.isErr) return resolve(name(sudid.asErr));
      if (status.isInBlock) resolve(null);
    }).catch(reject);
  });
}

// InBlock is enough locally: a solo Alice node among a 3-authority local preset
// may not finalize (GRANDPA). Matches rehearse-208 / upgrade.mjs.
async function sendInBlock(signed) {
  return new Promise((resolve, reject) => {
    signed.send(({ status, dispatchError }) => {
      if (dispatchError) {
        const m = dispatchError.isModule
          ? signed.registry.findMetaError(dispatchError.asModule)
          : null;
        reject(new Error(m ? `${m.section}.${m.name}` : dispatchError.toString()));
      } else if (status.isInBlock) resolve(status.asInBlock.toHex());
    }).catch(reject);
  });
}

// ---------------------------------------------------------------------------------------------
console.log("\n# 1. setCode 209 → 211");
let api = await connect();
const before = api.runtimeVersion.specVersion.toNumber();
ok(before === 209, `chain runs 209 (got ${before})`);
ok(!api.tx.pqKeys, "209 has no pqKeys pallet yet");

const code = u8aToHex(readFileSync(wasmPath));
ok(
  (await send(api, api.tx.sudo.sudoUncheckedWeight(api.tx.system.setCode(code), { refTime: 0, proofSize: 0 }))) ===
    null,
  "setCode 211 accepted",
);
const start = (await api.rpc.chain.getHeader()).number.toNumber();
for (let i = 0; i < 40 && (await api.rpc.state.getRuntimeVersion()).specVersion.toNumber() !== 211; i++) {
  await sleep(2_000);
}
await sleep(6_000);
await api.disconnect();
api = await connect(211);
ok(api.runtimeVersion.specVersion.toNumber() === 211, "chain runs 211");
ok(api.runtimeVersion.transactionVersion.toNumber() === 4, "transaction_version 4");
ok(!!api.tx.pqKeys, "pqKeys pallet present");
ok((await api.rpc.chain.getHeader()).number.toNumber() > start, "blocks continue after upgrade");
ok(!(await api.query.pqKeys.attesterPqRequired()).isTrue, "AttesterPqRequired still false");
ok(!(await api.query.coaliLedger.hybridRequired()).isTrue, "HybridRequired still false");

// ---------------------------------------------------------------------------------------------
console.log("\n# 2. Relayer PQ path — hybrid vote (attester still without PQ key)");
if (!(await api.query.coaliLedger.attesters(alice.address)).isSome) {
  ok((await send(api, api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(alice.address)))) === null, "Alice attester");
}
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
    await sendInBlock(signed);
  }
}

const decisionId = "11111111-2222-4333-8444-555555555555";
const id = hexToU8a(`0x${decisionId.replace(/-/g, "")}`);
const endsAt = Date.now() + 2 * 3600_000;
if ((await api.query.coaliLedger.decisions(id)).isNone) {
  const content = stringToU8a('{"q":"rehearse-211?"}');
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.coaliLedger.registerDecision(id, u8aToHex(content), 0, endsAt, 10),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendInBlock(signed);
  console.log("ok - decision registered");
}

{
  const uri = `${MASTER}//coali//u//rehearse-hybrid//vote//${decisionId}`;
  const voter = keyring.addFromUri(uri);
  const mldsa = mldsaKeypairFromUri(uri);
  const salt = "cc".repeat(32);
  const commitment = commitmentOf(decisionId, "yes", salt);
  const payload = votePayloadV2(decisionId, voter.publicKey, commitment, "Direct", mldsa.publicKey, CHAIN_TAG);
  const proof = userProofHybrid(voter.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed, mldsaSig } = await signWithOptionalPq(
    api,
    api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  ok(!mldsaSig, "attester CheckPqSignature is None before register");
  await sendInBlock(signed);
  ok((await api.query.coaliLedger.votes(id, voter.address)).isSome, "hybrid vote recorded");
}

// ---------------------------------------------------------------------------------------------
console.log("\n# 3. register_pq_key for attester, then PQ-signed call");
const aliceSeed = randomBytes(32);
const aliceMldsa = mldsaKeypairFromSeed(aliceSeed);
{
  ok(!(await hasRegisteredPqKey(api, alice.address)), "Alice has no PQ key yet");
  const payload = registerPayload(CHAIN_TAG, alice.address, aliceMldsa.publicKey);
  const sig = mldsaSign(payload, aliceMldsa.secretKey);
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.pqKeys.registerPqKey(u8aToHex(aliceMldsa.publicKey), u8aToHex(sig), null),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendInBlock(signed);
  ok(await hasRegisteredPqKey(api, alice.address), "Alice PQ key registered");
}
{
  // Classic vote still accepted while HybridRequired=false, with CheckPq on attester.
  const uri = `${MASTER}//coali//u//rehearse-classic//vote//${decisionId}`;
  const voter = keyring.addFromUri(uri);
  const salt = "dd".repeat(32);
  const commitment = commitmentOf(decisionId, "no", salt);
  const payload = votePayload(decisionId, voter.publicKey, commitment, "Direct", CHAIN_TAG);
  const proof = userProofClassic(voter.sign(payload));
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed, mldsaSig } = await signWithOptionalPq(
    api,
    api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
  );
  ok(!!mldsaSig, "attester CheckPqSignature present after register");
  await sendInBlock(signed);
  ok((await api.query.coaliLedger.votes(id, voter.address)).isSome, "classic vote with PQ attester OK");
}

// ---------------------------------------------------------------------------------------------
console.log("\n# 4. Registered-wallet transfer");
{
  const nFund = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed: fund } = await signWithOptionalPq(
    api,
    api.tx.balances.transferKeepAlive(wallet.address, 10_000_000_000_000n),
    alice,
    { nonce: nFund, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
  );
  await sendInBlock(fund);

  // Wallet derives durable ML-DSA from the same seed the SDK uses (relayer-side seed for rehearsal).
  // Match sdk walletPq: normalizeWords isn't needed for raw 0x seed; URI = `${secret}//coali//pq//wallet`.
  const walletUri = `${WALLET_SEED}//coali//pq//wallet`;
  const walletMldsa = mldsaKeypairFromUri(walletUri);
  const regPayload = registerPayload(CHAIN_TAG, wallet.address, walletMldsa.publicKey);
  const regSig = mldsaSign(regPayload, walletMldsa.secretKey);
  const nReg = (await api.rpc.system.accountNextIndex(wallet.address)).toNumber();
  const { signed: reg } = await signWithOptionalPq(
    api,
    api.tx.pqKeys.registerPqKey(u8aToHex(walletMldsa.publicKey), u8aToHex(regSig), null),
    wallet,
    { nonce: nReg, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendInBlock(reg);
  ok(await hasRegisteredPqKey(api, wallet.address), "wallet PQ key registered");

  const nTx = (await api.rpc.system.accountNextIndex(wallet.address)).toNumber();
  const { signed: xfer, mldsaSig } = await signWithOptionalPq(
    api,
    api.tx.balances.transferKeepAlive(bob.address, 1_000_000_000n),
    wallet,
    { nonce: nTx, chainTag: CHAIN_TAG, mldsa: walletMldsa },
  );
  ok(!!mldsaSig, "wallet transfer carries CheckPqSignature");
  await sendInBlock(xfer);
  ok(true, "registered-wallet transfer OK");
}

// ---------------------------------------------------------------------------------------------
console.log("\n# 5. HybridRequired then AttesterPqRequired (DEPLOY-ORDER optional flags)");
{
  const n1 = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed: s1 } = await signWithOptionalPq(
    api,
    api.tx.sudo.sudo(api.tx.coaliLedger.setHybridRequired(true)),
    alice,
    { nonce: n1, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
  );
  await sendInBlock(s1);
  ok((await api.query.coaliLedger.hybridRequired()).isTrue, "HybridRequired enabled");

  // Classic vote must now fail; hybrid still works.
  {
    const uri = `${MASTER}//coali//u//rehearse-classic-after//vote//${decisionId}`;
    const voter = keyring.addFromUri(uri);
    const salt = "ee".repeat(32);
    const commitment = commitmentOf(decisionId, "yes", salt);
    const payload = votePayload(decisionId, voter.publicKey, commitment, "Direct", CHAIN_TAG);
    const proof = userProofClassic(voter.sign(payload));
    const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
      alice,
      { nonce: n, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
    );
    let err = null;
    try {
      await sendInBlock(signed);
    } catch (e) {
      err = String(e.message || e);
    }
    ok(err === "coaliLedger.HybridRequired", `classic vote refused after HybridRequired (${err})`);
  }
  {
    const uri = `${MASTER}//coali//u//rehearse-hybrid-after//vote//${decisionId}`;
    const voter = keyring.addFromUri(uri);
    const mldsa = mldsaKeypairFromUri(uri);
    const salt = "ff".repeat(32);
    const commitment = commitmentOf(decisionId, "no", salt);
    const payload = votePayloadV2(decisionId, voter.publicKey, commitment, "Direct", mldsa.publicKey, CHAIN_TAG);
    const proof = userProofHybrid(voter.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
    const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
      alice,
      { nonce: n, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
    );
    await sendInBlock(signed);
    ok((await api.query.coaliLedger.votes(id, voter.address)).isSome, "hybrid vote OK after HybridRequired");
  }

  const n2 = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed: s2 } = await signWithOptionalPq(
    api,
    api.tx.sudo.sudo(api.tx.pqKeys.setAttesterPqRequired(true)),
    alice,
    { nonce: n2, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
  );
  await sendInBlock(s2);
  ok((await api.query.pqKeys.attesterPqRequired()).isTrue, "AttesterPqRequired enabled");

  // Attester without PQ cannot operate — Bob as a fresh attester with no key.
  // Validation returns InvalidTransaction::Custom(1) (see CheckPqSignature).
  {
    const nAdd = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed: addBob } = await signWithOptionalPq(
      api,
      api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(bob.address)),
      alice,
      { nonce: nAdd, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
    );
    await sendInBlock(addBob);
    ok((await api.query.coaliLedger.attesters(bob.address)).isSome, "Bob is an attester");
    ok(!(await hasRegisteredPqKey(api, bob.address)), "Bob has no PQ key");

    const nFund = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
    const { signed: fundBob } = await signWithOptionalPq(
      api,
      api.tx.balances.transferKeepAlive(bob.address, 5_000_000_000_000n),
      alice,
      { nonce: nFund, chainTag: CHAIN_TAG, mldsa: aliceMldsa },
    );
    await sendInBlock(fundBob);

    const uri = `${MASTER}//coali//u//bob-vote//vote//${decisionId}`;
    const voter = keyring.addFromUri(uri);
    const mldsa = mldsaKeypairFromUri(uri);
    const salt = "11".repeat(32);
    const commitment = commitmentOf(decisionId, "yes", salt);
    const payload = votePayloadV2(decisionId, voter.publicKey, commitment, "Direct", mldsa.publicKey, CHAIN_TAG);
    const proof = userProofHybrid(voter.sign(payload), mldsa.publicKey, mldsaSign(payload, mldsa.secretKey));
    const n = (await api.rpc.system.accountNextIndex(bob.address)).toNumber();
    const { signed } = await signWithOptionalPq(
      api,
      api.tx.coaliLedger.recordVote(id, voter.address, commitment, "Direct", proof),
      bob,
      { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
    );
    let err = null;
    try {
      await sendInBlock(signed);
    } catch (e) {
      err = String(e.message || e);
    }
    ok(
      /Invalid|Custom\(1\)|BadProof|1010|priority/i.test(err || ""),
      `attester without PQ refused at validation (${err})`,
    );
  }
}

await api.disconnect();
console.log("\nrehearse-211 done");
