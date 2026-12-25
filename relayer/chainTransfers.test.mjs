import { test } from "node:test";
import assert from "node:assert/strict";
import { chainTransfersEnabled, claimed, queueAction, rememberSentAlert, OVER_CAP_ERROR } from "./chainTransfers.mjs";

const on = { flag: "true", network: "testnet", welcomeReady: true };

test("the queue stays off unless the flag is exactly true on testnet with the ops key", () => {
  assert.equal(chainTransfersEnabled(on), true);
  assert.equal(chainTransfersEnabled({ ...on, flag: undefined }), false);
  assert.equal(chainTransfersEnabled({ ...on, flag: "false" }), false);
  assert.equal(chainTransfersEnabled({ ...on, flag: "1" }), false);
  assert.equal(chainTransfersEnabled({ ...on, network: "mainnet" }), false);
  assert.equal(chainTransfersEnabled({ ...on, welcomeReady: false }), false);
});

test("a pending row at or under 1000 ZOOZ is sent once, approval or not", () => {
  assert.deepEqual(queueAction({ status: "pending", amount: 1, super_admin_approved: false }), {
    action: "send",
    planck: "1000000000",
  });
  assert.equal(queueAction({ status: "pending", amount: "1000", super_admin_approved: false }).action, "send");
});

test("above 1000 ZOOZ sends only with super_admin approval", () => {
  assert.deepEqual(queueAction({ status: "pending", amount: 1001, super_admin_approved: false }), {
    action: "fail",
    error: OVER_CAP_ERROR,
  });
  assert.deepEqual(queueAction({ status: "pending", amount: "5000", super_admin_approved: true }), {
    action: "send",
    planck: "5000000000000",
  });
});

test("a sent row is alerted and never treated as a new send", () => {
  assert.deepEqual(queueAction({ status: "sent", amount: 1, super_admin_approved: true }), { action: "alert" });
  assert.equal(queueAction({ status: "confirmed", amount: 1 }).action, "skip");
  assert.equal(queueAction({ status: "failed", amount: 1 }).action, "skip");
});

test("the pending claim is accepted only when this row alone moved", () => {
  assert.equal(claimed([{ id: "8f1c0c2e-6b4a-4e3a-9c1d-2a6e5b7c9d01", status: "sent" }]), true);
  assert.equal(claimed([]), false);
  assert.equal(claimed(null), false);
  assert.equal(claimed([{ id: "a" }, { id: "b" }]), false);
});

test("a parked sent row is alerted once", () => {
  const seen = new Set();
  assert.equal(rememberSentAlert("8f1c0c2e-6b4a-4e3a-9c1d-2a6e5b7c9d01", seen), true);
  assert.equal(rememberSentAlert("8f1c0c2e-6b4a-4e3a-9c1d-2a6e5b7c9d01", seen), false);
  assert.equal(rememberSentAlert("1b2c3d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d", seen), true);
});

test("a failed send decision carries the error and does not build a transfer", () => {
  const decision = queueAction({ status: "pending", amount: "nope", super_admin_approved: true });
  assert.equal(decision.action, "fail");
  assert.equal("planck" in decision, false);
});
