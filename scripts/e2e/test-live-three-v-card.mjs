// Local only: the decision "Avec 3 V" card follows the live threeVOf rule.
// Withdraw person-sign certification → scan threeVVotes drops, stored ThreeVVoteCount stays.
// Usage: node test-live-three-v-card.mjs [ws://127.0.0.1:9944] [http://127.0.0.1:8091/api]

import { ApiPromise, WsProvider } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { stringToU8a, u8aToHex } from "@polkadot/util";
import { cryptoWaitReady } from "@polkadot/util-crypto";
import { userProofClassic } from "../../relayer/voteCodec.mjs";
import {
  CHECK_PQ_SIGNED_EXTENSIONS,
  ensurePqExtensionRegistered,
} from "../../relayer/pqExtension.mjs";

const ws = process.argv[2] ?? "ws://127.0.0.1:9944";
const scanApi = process.argv[3] ?? "http://127.0.0.1:8091/api";
const CHAIN_TAG = stringToU8a("coali-01");
const decisionId = "0x" + "3a".repeat(16);

await cryptoWaitReady();
const api = await ApiPromise.create({
  provider: new WsProvider(ws),
  noInitWarn: true,
  signedExtensions: CHECK_PQ_SIGNED_EXTENSIONS,
});
ensurePqExtensionRegistered(api);
const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
const alice = keyring.addFromUri("//Alice");
const voter = keyring.addFromUri("//217//live-3v");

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

async function scanDecision() {
  const res = await fetch(`${scanApi}/decision/${decisionId}`);
  if (!res.ok) throw new Error(`scan decision ${res.status}`);
  return res.json();
}

async function waitScan(pred, label) {
  const start = Date.now();
  let last;
  while (Date.now() - start < 20_000) {
    last = await scanDecision();
    if (pred(last)) return last;
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`FAIL: ${label}: ${JSON.stringify(last)}`);
}

const spec = api.runtimeVersion.specVersion.toNumber();
check(spec >= 217, `spec ${spec} is 217`);

if (!(await api.query.coaliLedger.attesters(alice.address)).isSome) {
  check((await send(api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(alice.address)))) === null, "Alice is a ledger attester");
}
if (!(await api.query.proofOfTrust.identityAttesters(alice.address)).isSome) {
  check(
    (await send(api.tx.sudo.sudo(api.tx.proofOfTrust.addIdentityAttester(alice.address)))) === null,
    "Alice is an identity attester",
  );
}
if ((await api.query.identity.kycGateways(1)).isNone) {
  check(
    (await send(api.tx.sudo.sudo(api.tx.identity.approveKycGateway(1, alice.address, "ZOOZ", 1)))) === null,
    "gateway 1 approved",
  );
}
check(
  (await send(api.tx.sudo.sudo(api.tx.identity.certifyAppPersonSign(alice.address, "1.0", Date.now(), Date.now())))) === null,
  "person-sign certified",
);
check((await send(api.tx.coaliLedger.setElectorate(alice.address, 1000))) === null, "electorate set");

const content = u8aToHex(
  stringToU8a(JSON.stringify({ options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }], question: "3V?" })),
);
const endsAt = Date.now() + 2 * 3600_000;
check(
  (await send(api.tx.coaliLedger.registerDecision(decisionId, content, 24, endsAt, 10))) === null,
  "position decision registered",
);

const commitment = "0x" + "22".repeat(32);
const votePayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    decisionId,
    voter.address,
    commitment,
    0,
  ])
  .toU8a();
const expiresAt = Date.now() + 3_600_000;
const nonce = (await api.query.coaliLedger.certifiedVoteTicketNonces(voter.address)).toNumber();
const nullifier = "0x" + "09".repeat(32);
const ticketPayload = api.registry
  .createType("(Bytes, [u8;8], Hash, [u8;16], AccountId, [u8;32], u8, bool, bool, u32, u32, u64)", [
    u8aToHex(stringToU8a("zooz/ticket/vote/v2")),
    CHAIN_TAG,
    api.genesisHash,
    decisionId,
    voter.address,
    nullifier,
    3,
    true,
    true,
    1,
    nonce,
    expiresAt,
  ])
  .toU8a();
check(
  (await send(
    api.tx.coaliLedger.recordCertifiedVote(
      decisionId,
      voter.address,
      commitment,
      "Direct",
      userProofClassic(voter.sign(votePayload)),
      {
        nullifier,
        level: 3,
        over18: true,
        attester: alice.address,
        countsAsNational: true,
        gatewayId: 1,
        nonce,
        expiresAt,
        signature: userProofClassic(alice.sign(ticketPayload)),
      },
    ),
  )) === null,
  "certified green vote recorded",
);

const storedBefore = (await api.query.coaliLedger.threeVVoteCount(decisionId)).toNumber();
check(storedBefore === 1, `stored ThreeVVoteCount is ${storedBefore}`);
const before = await waitScan((d) => d.threeVVotes === 1, "card starts at 1");
check(before.threeVVotes === 1, "scan card Avec 3 V is 1");

check(
  (await send(api.tx.sudo.sudo(api.tx.identity.withdrawAppPersonSign(alice.address)))) === null,
  "person-sign certification withdrawn",
);
const storedAfter = (await api.query.coaliLedger.threeVVoteCount(decisionId)).toNumber();
check(storedAfter === 1, `stored ThreeVVoteCount stays ${storedAfter}`);
// Scan caches /decision for 6 s.
await new Promise((r) => setTimeout(r, 6_500));
const after = await waitScan((d) => d.threeVVotes === 0, "card drops after withdrawal");
check(after.threeVVotes === 0, "scan card Avec 3 V drops to 0");

await api.disconnect();
console.log("live 3 V card test passed");
