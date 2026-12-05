#!/usr/bin/env node
// Local-chain 211: register wallet PQ key, transfer with CheckPq OK, transfer without PQ refused.
// Requires: scripts/local-net.sh (release node) on ws://127.0.0.1:9944
import { Keyring } from "@polkadot/keyring";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import { stringToU8a } from "@polkadot/util";
import { connect } from "../dist/chain.js";
import {
  createPqRegistration,
  getPqKey,
  pqKeyMatchesWallet,
  signWithOptionalPq,
  walletMlDsaKeypair,
  CHAIN_TAG_DEFAULT,
} from "../dist/index.js";

const WS = process.env.CHAIN_WS || "ws://127.0.0.1:9944";
const CHAIN_TAG = stringToU8a(CHAIN_TAG_DEFAULT);
const WALLET_SEED = `0x${"cd".repeat(32)}`;

await cryptoWaitReady();
const api = await connect(WS);
const spec = api.runtimeVersion.specVersion.toNumber();
if (spec < 211) {
  console.error(`need runtime >= 211 (got ${spec})`);
  process.exit(1);
}

const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const alice = keyring.addFromUri("//Alice");
const wallet = keyring.addFromUri(WALLET_SEED);
const bob = keyring.addFromUri("//Bob");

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

async function trySend(signed) {
  try {
    await sendFinalized(signed);
    return { ok: true };
  } catch (e) {
    return { ok: false, err: String(e.message || e) };
  }
}

// Fund the wallet so it can pay fees.
{
  const n = (await api.rpc.system.accountNextIndex(alice.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.balances.transferKeepAlive(wallet.address, 10_000_000_000_000n),
    alice,
    { nonce: n, chainTag: CHAIN_TAG, mldsa: null },
  );
  await sendFinalized(signed);
  console.log("funded wallet");
}

const reg = createPqRegistration({
  mnemonicOrSeed: WALLET_SEED,
  account: wallet.address,
  chainTag: CHAIN_TAG,
});

if (!(await getPqKey(api, wallet.address))) {
  const n = (await api.rpc.system.accountNextIndex(wallet.address)).toNumber();
  const tx = api.tx.pqKeys.registerPqKey(...reg.registerArgs);
  // First registration: CheckPqSignature = None
  const { signed } = await signWithOptionalPq(api, tx, wallet, {
    nonce: n,
    chainTag: CHAIN_TAG,
    mldsa: null,
  });
  await sendFinalized(signed);
  console.log("registered wallet PQ key", reg.mldsaPk.slice(0, 18) + "…");
} else {
  console.log("wallet PQ key already on chain");
}

const onChain = await getPqKey(api, wallet.address);
if (!onChain) throw new Error("AccountPqKeys empty after register");
if (!(await pqKeyMatchesWallet(api, wallet.address, WALLET_SEED))) {
  throw new Error("on-chain PQ key does not match derived wallet key");
}
console.log("getPqKey matches derived key");

const mldsa = walletMlDsaKeypair(WALLET_SEED);

// Transfer WITH CheckPqSignature must succeed.
{
  const n = (await api.rpc.system.accountNextIndex(wallet.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.balances.transferKeepAlive(bob.address, 1_000_000_000n),
    wallet,
    { nonce: n, tip: 1000n, chainTag: CHAIN_TAG, mldsa },
  );
  const r = await trySend(signed);
  if (!r.ok) throw new Error(`PQ transfer failed: ${r.err}`);
  console.log("transfer with CheckPqSignature + tip OK");
}

// Transfer WITHOUT CheckPqSignature must be refused (BadProof / invalid).
{
  const n = (await api.rpc.system.accountNextIndex(wallet.address)).toNumber();
  const { signed } = await signWithOptionalPq(
    api,
    api.tx.balances.transferKeepAlive(bob.address, 1_000_000_000n),
    wallet,
    { nonce: n, tip: 1000n, chainTag: CHAIN_TAG, mldsa: null },
  );
  const r = await trySend(signed);
  if (r.ok) throw new Error("transfer without CheckPqSignature was accepted (expected refuse)");
  console.log("transfer without CheckPqSignature refused:", r.err);
}

console.log("wallet-pq-local: all checks passed");
await api.disconnect();
