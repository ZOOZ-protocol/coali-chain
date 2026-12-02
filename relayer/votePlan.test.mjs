import { test } from "node:test";
import assert from "node:assert/strict";
import { Keyring } from "@polkadot/keyring";
import { u8aToHex } from "@polkadot/util";
import { cryptoWaitReady, signatureVerify } from "@polkadot/util-crypto";
import { commitmentOf, votePayload } from "./voteCodec.mjs";
import { voteSigningPlan } from "./votePlan.mjs";

const DECISION = "11111111-2222-4333-8444-555555555555";
const OPTION = "yes";
const SALT = "ab".repeat(32);

test("a direct vote with a wallet is signed by the subkey, not the master seed", async () => {
  await cryptoWaitReady();
  const keyring = new Keyring({ type: "sr25519", ss58Format: 42 });
  const sub = keyring.addFromUri(`0x${"11".repeat(32)}//coali//vote//${DECISION}`);
  const master = keyring.addFromUri(`0x${"22".repeat(32)}//coali//u//user//vote//${DECISION}`);
  assert.notEqual(sub.address, master.address);
  const commitment = commitmentOf(DECISION, OPTION, SALT);
  const payload = votePayload(DECISION, sub.publicKey, commitment, "Direct");
  const signature = sub.sign(payload);
  assert.equal(signatureVerify(payload, signature, sub.publicKey).isValid, true);
  assert.equal(signatureVerify(payload, signature, master.publicKey).isValid, false);
  const plan = voteSigningPlan({
    kind: "Direct",
    signed_by: "wallet",
    has_wallet: true,
    voter_public: u8aToHex(sub.publicKey),
    voter_signature: u8aToHex(signature),
  });
  assert.equal(plan, "wallet");
});

test("a vote without a wallet stays on the relayer", () => {
  assert.equal(voteSigningPlan({ kind: "Direct", signed_by: "relayer", has_wallet: false }), "relayer");
});

test("a direct vote for a wallet user without a signature is refused once signatures are required", () => {
  assert.throws(
    () => voteSigningPlan({ kind: "Direct", signed_by: "relayer", has_wallet: true }),
    /refusing to server-sign a direct vote/,
  );
});

test("a direct vote for a wallet user without a signature is signed by the relayer while the setting is off", () => {
  assert.equal(
    voteSigningPlan(
      { kind: "Direct", signed_by: "relayer", has_wallet: true },
      { allowUnsignedWalletDirect: true },
    ),
    "relayer",
  );
});

test("a frozen copied vote is Inferred and signed by the relayer even when a wallet exists", () => {
  assert.equal(
    voteSigningPlan({ kind: "Inferred", signed_by: "relayer", has_wallet: true }),
    "relayer",
  );
});

test("a wallet signature on an inferred vote is refused", () => {
  assert.throws(
    () => voteSigningPlan({ kind: "Inferred", signed_by: "wallet", voter_public: "0x01", voter_signature: "0x02" }),
    /only valid for a direct vote/,
  );
});
