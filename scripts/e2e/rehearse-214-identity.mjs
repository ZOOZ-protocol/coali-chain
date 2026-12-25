// Local identity rehearsal against a node already running runtime 217.
// Does not upgrade the testnet. Usage: node rehearse-214-identity.mjs [ws://127.0.0.1:9944]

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
check(spec >= 217, `spec ${spec} has identity 217`);
check(!!api.tx.identity?.attestKyc, "identity.attestKyc exists");
check(!!api.tx.identity?.eraseKyc, "identity.eraseKyc exists");
check(!!api.tx.proofOfTrust?.attestIdentity, "old yes/no attestIdentity stays");
check(api.tx.identity.attestKyc.meta.args.length === 4, "attestKyc has 4 args: address, level, adult, expiry");

const expiresAt = Date.now() + 86_400_000;
check(
  (await send(api.tx.identity.attestKyc(bob.address, 3, true, expiresAt))) === null,
  "gateway writes KYC on Bob's sub-address",
);
const rec = await api.query.identity.kycAttestations(bob.address);
check(rec.length === 1 && rec[0].level.toNumber() === 3, "KYC stored with level 3");
check(rec[0].certifiedZooz.isTrue, "gateway KYC is certified ZOOZ");
check(rec[0].expiresAt.toNumber() === expiresAt, "KYC stores expires_at");
check(rec[0].over18.isTrue, "KYC stores adult yes/no");
const json = JSON.stringify(rec.toJSON());
check(!json.includes("person") && !/"country"/i.test(json), "KYC record has no person code and no country");
check((await api.query.proofOfTrust.verified(bob.address)).isNone, "sub-address is not stamped in the old Verified map");

check(
  (await send(api.tx.identity.attestKyc(charlie.address, 1, true, expiresAt))) === null,
  "chain does not refuse a second KYC on another address",
);
check(
  (await send(api.tx.identity.attestKyc(bob.address, 2, true, expiresAt))) === null,
  "same KYC sub-address may hold several attestations",
);
check((await api.query.identity.kycAttestations(bob.address)).length === 2, "Bob holds two attestations");

check((await send(api.tx.identity.eraseKyc(), bob)) === null, "holder erases KYC");
check((await api.query.identity.kycAttestations(bob.address)).length === 0, "erased KYC list is empty");

await api.disconnect();
console.log("217 identity rehearsal passed");
