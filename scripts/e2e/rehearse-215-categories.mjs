// Local runtime 215+ rehearsal, updated for 217 KYC: no person country, 36 original
// categories stay readable. Does not touch the testnet.
// Usage: node rehearse-215-categories.mjs [ws://127.0.0.1:9944]

import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import {
  CHECK_PQ_SIGNED_EXTENSIONS,
  ensurePqExtensionRegistered,
} from "../../relayer/pqExtension.mjs";

const ws = process.argv[2] ?? "ws://127.0.0.1:9944";
await cryptoWaitReady();
const api = await ApiPromise.create({
  provider: new WsProvider(ws),
  noInitWarn: true,
  signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
});
ensurePqExtensionRegistered(api);
const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const alice = keyring.addFromUri("//Alice");
const bob = keyring.addFromUri("//Bob");
const charlie = keyring.addFromUri("//Charlie");

function send(tx, signer = alice) {
  return new Promise((resolve, reject) => {
    tx.signAndSend(signer, ({ status, dispatchError }) => {
      if (dispatchError) {
        const m = dispatchError.isModule ? api.registry.findMetaError(dispatchError.asModule) : null;
        return resolve(m ? `${m.section}.${m.name}` : dispatchError.toString());
      }
      if (status.isInBlock) resolve(null);
    }).catch(reject);
  });
}
const check = (cond, msg) => {
  if (!cond) throw new Error(`FAIL: ${msg}`);
  console.log(`ok - ${msg}`);
};

const spec = api.runtimeVersion.specVersion.toNumber();
check(spec >= 215, `spec ${spec} has position countries`);
check(!!api.tx.identity?.attestKyc, "identity.attestKyc exists");
check(!!api.tx.proofOfTrust?.attestIdentity, "old yes/no attestIdentity stays");
check(!!api.tx.coaliLedger?.recordVote, "relayer recordVote stays");
check(!!api.tx.coaliLedger?.recordTrust, "relayer recordTrust stays");
check(!!api.tx.coaliLedger?.registerDecision, "relayer registerDecision stays");
if (spec >= 217) {
  check(api.tx.identity.attestKyc.meta.args.length === 4, "217 attestKyc has 4 args, no country");
  check(!!api.tx.coaliLedger?.changeEndsAt, "changeEndsAt exists");
}

const expiresAt = Date.now() + 86_400_000;
if (spec >= 217) {
  check(
    (await send(api.tx.identity.attestKyc(bob.address, 3, true, expiresAt))) === null,
    "gateway writes KYC on Bob's sub-address",
  );
  const rec = await api.query.identity.kycAttestations(bob.address);
  check(rec.length === 1 && rec[0].level.toNumber() === 3, "KYC stored with level 3");
  check(!JSON.stringify(rec.toJSON()).includes("country"), "KYC record has no person country");
  check((await api.query.proofOfTrust.verified(bob.address)).isNone, "KYC sub-address is not in the old Verified map");
  check(
    (await send(api.tx.identity.attestKyc(charlie.address, 1, true, expiresAt))) === null,
    "chain does not refuse a second KYC address",
  );
  check(
    (await send(api.tx.identity.attestKyc(bob.address, 2, true, expiresAt))) === null,
    "same KYC sub-address may hold several attestations",
  );
}

const entries = await api.query.coaliLedger.categories.entries();
check(entries.length >= 36, `at least 36 categories readable, got ${entries.length}`);
const original = entries.filter(([key]) => key.args[0].toNumber() <= 36);
check(original.length === 36, `36 original categories readable, got ${original.length}`);
const positions = [];
for (const [key, value] of original) {
  const id = key.args[0].toNumber();
  const c = value.unwrap();
  const kind = c.kind.isPosition ? "position" : "domain";
  const country = c.country?.isSome ? c.country.unwrap().toHuman() : null;
  if (kind === "domain") check(country == null, `domain ${id} has no country`);
  if (kind === "position") positions.push(id);
}
check(positions.length === 12, `12 original positions readable, got ${positions.length}`);

await api.disconnect();
console.log("215 rehearsal passed");
