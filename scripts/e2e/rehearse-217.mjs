// Local runtime 217 rehearsal: KYC without country, certified ticket, second vote refused,
// uncertified vote counted, end date changeable until the first vote, catalog readable.
// Does not touch the testnet.
// Usage: node rehearse-217.mjs [ws://127.0.0.1:9944]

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
const CHAIN_TAG = stringToU8a("coali-01");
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

const spec = api.runtimeVersion.specVersion.toNumber();
check(spec >= 217, `spec ${spec} is 217`);
check(!!api.tx.identity?.attestKyc, "identity.attestKyc exists");
check(!!api.tx.coaliLedger?.recordCertifiedVote, "recordCertifiedVote exists");
check(!!api.tx.coaliLedger?.changeEndsAt, "changeEndsAt exists");
check(!!api.tx.coaliLedger?.recordVote, "relayer recordVote stays");

const expiresAt = Date.now() + 86_400_000;
check((await send(api.tx.identity.attestKyc(bob.address, 3, true, expiresAt))) === null, "KYC written");
const kyc = await api.query.identity.kycAttestations(bob.address);
check(kyc.length === 1 && kyc[0].level.toNumber() === 3, "KYC level 3, no country key");

if (!(await api.query.coaliLedger.attesters(alice.address)).isSome) {
  check((await send(api.tx.sudo.sudo(api.tx.coaliLedger.addAttester(alice.address)))) === null, "Alice is a ledger attester");
}
if (!(await api.query.proofOfTrust.identityAttesters(alice.address)).isSome) {
  check(
    (await send(api.tx.sudo.sudo(api.tx.proofOfTrust.addIdentityAttester(alice.address)))) === null,
    "Alice is an identity attester",
  );
}
check((await send(api.tx.coaliLedger.setElectorate(alice.address, 1000))) === null, "electorate set");

const decisionId = "0x" + "21".repeat(16);
const content = u8aToHex(
  stringToU8a(JSON.stringify({ options: [{ id: "no", text: "No" }, { id: "yes", text: "Yes" }], question: "217?" })),
);
const endsAt = Date.now() + 2 * 3600_000;
check(
  (await send(api.tx.coaliLedger.registerDecision(decisionId, content, 21, endsAt, 10))) === null,
  "decision registered",
);
const later = endsAt + 3600_000;
check((await send(api.tx.coaliLedger.changeEndsAt(decisionId, later))) === null, "end date changes before any vote");

const uncertified = keyring.addFromUri("//217//uncertified");
const uncertifiedCommitment = "0x" + "11".repeat(32);
const uncertifiedPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    decisionId,
    uncertified.address,
    uncertifiedCommitment,
    0,
  ])
  .toU8a();
check(
  (await send(
    api.tx.coaliLedger.recordVote(
      decisionId,
      uncertified.address,
      uncertifiedCommitment,
      "Direct",
      userProofClassic(uncertified.sign(uncertifiedPayload)),
    ),
  )) === null,
  "uncertified vote recorded",
);
check((await api.query.coaliLedger.uncertifiedVoteCount(decisionId)).toNumber() === 1, "uncertified count is 1, not 0");
check((await api.query.coaliLedger.certifiedVoteCount(decisionId)).toNumber() === 0, "certified count stays 0");
check(
  (await send(api.tx.coaliLedger.changeEndsAt(decisionId, later + 3600_000))) === "coaliLedger.EndDateLocked",
  "end date locked after the first vote",
);

const certified = keyring.addFromUri("//217//certified");
const certifiedCommitment = "0x" + "22".repeat(32);
const certifiedPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    decisionId,
    certified.address,
    certifiedCommitment,
    0,
  ])
  .toU8a();
const nullifier = new Uint8Array(32).fill(9);
check(
  (await send(
    api.tx.coaliLedger.recordCertifiedVote(
      decisionId,
      certified.address,
      certifiedCommitment,
      "Direct",
      userProofClassic(certified.sign(certifiedPayload)),
      voteTicket(certified, decisionId, nullifier),
    ),
  )) === null,
  "certified vote recorded",
);
check((await api.query.coaliLedger.certifiedVoteCount(decisionId)).toNumber() === 1, "certified count is 1");
check((await api.query.coaliLedger.uncertifiedVoteCount(decisionId)).toNumber() === 1, "certified vote is not also uncertified");

const second = keyring.addFromUri("//217//second");
const secondCommitment = "0x" + "33".repeat(32);
const secondPayload = api.registry
  .createType("(Bytes, [u8;8], [u8;16], AccountId, [u8;32], u8)", [
    u8aToHex(stringToU8a("coali/vote/v1")),
    CHAIN_TAG,
    decisionId,
    second.address,
    secondCommitment,
    0,
  ])
  .toU8a();
check(
  (await send(
    api.tx.coaliLedger.recordCertifiedVote(
      decisionId,
      second.address,
      secondCommitment,
      "Direct",
      userProofClassic(second.sign(secondPayload)),
      voteTicket(second, decisionId, nullifier),
    ),
  )) === "coaliLedger.NullifierUsed",
  "second certified vote with the same nullifier is refused",
);

check((await send(api.tx.identity.eraseKyc(), bob)) === null, "holder erases KYC");
check((await api.query.coaliLedger.voteCount(decisionId)).toNumber() === 2, "old votes stay after KYC erasure");

const cats = await api.query.coaliLedger.categories.keys();
check(cats.length >= 36, `categories readable, got ${cats.length}`);

await api.disconnect();
console.log("217 rehearsal passed");
