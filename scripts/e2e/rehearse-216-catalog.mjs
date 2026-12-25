// Local runtime 216+ rehearsal, updated for 217 KYC: original ids stay, the public
// catalog is readable, original posts carry IL, France has its own prime minister.
// Does not touch the testnet.
// Usage: node rehearse-216-catalog.mjs [ws://127.0.0.1:9944]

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
check(spec >= 216, `spec ${spec} has the public catalog`);
check(!!api.tx.identity?.attestKyc, "identity.attestKyc exists");
check(!!api.tx.proofOfTrust?.attestIdentity, "old yes/no attestIdentity stays");
check(!!api.tx.coaliLedger?.recordVote, "relayer recordVote stays");
check(!!api.tx.coaliLedger?.recordTrust, "relayer recordTrust stays");
check(!!api.tx.coaliLedger?.registerDecision, "relayer registerDecision stays");

const expiresAt = Date.now() + 86_400_000;
if (spec >= 217) {
  check(api.tx.identity.attestKyc.meta.args.length === 4, "217 attestKyc has 4 args, no country");
  check(
    (await send(api.tx.identity.attestKyc(bob.address, 3, true, expiresAt))) === null,
    "gateway writes KYC on Bob's sub-address",
  );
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
check(entries.length > 1000, `public catalog readable, got ${entries.length}`);
const byId = new Map();
const seen = new Set();
for (const [key, value] of entries) {
  const id = key.args[0].toNumber();
  const c = value.unwrap();
  const kind = c.kind.isPosition ? "position" : "domain";
  const country = c.country?.isSome ? new TextDecoder().decode(c.country.unwrap().toU8a()) : null;
  const catKey = new TextDecoder().decode(c.key.toU8a(true));
  byId.set(id, { kind, country, key: catKey });
  if (kind === "domain") check(country == null, `domain ${id} has no country`);
  if (kind === "position") {
    check(country && /^[A-Z]{2}$/.test(country), `position ${id} has a country`);
    const pair = `${country}:${catKey}`;
    check(!seen.has(pair), `no duplicate ${pair}`);
    seen.add(pair);
  }
}
check(byId.get(24)?.key === "prime_minister" && byId.get(24)?.country === "IL", "id 24 stays Israel's prime minister");
check(byId.get(36)?.key === "army_spokesperson" && byId.get(36)?.country === "IL", "id 36 stays");
check(byId.get(1)?.kind === "domain", "id 1 stays economy");
const frPm = [...byId.values()].find((c) => c.key === "prime_minister" && c.country === "FR");
check(!!frPm, "France has its own prime minister");
const unSg = [...byId.values()].find((c) => c.key === "un_secretary_general" && c.country === "UN");
check(!!unSg, "UN Secretary-General is in the catalog");

await api.disconnect();
console.log("216 rehearsal passed");
