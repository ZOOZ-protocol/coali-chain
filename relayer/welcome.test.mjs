import { test } from "node:test";
import assert from "node:assert/strict";
import { welcomeAction } from "./welcome.mjs";

test("a first wallet with no welcome transfer is paid once", () => {
  assert.equal(welcomeAction([]), "pay");
});

test("a new wallet on an account that already received the gift is not paid again", () => {
  assert.equal(welcomeAction([{ tx_hash: "0xabc" }]), "skip");
});

test("an unreadable welcome history is not paid", () => {
  assert.equal(welcomeAction(null), "skip");
  assert.equal(welcomeAction(undefined), "skip");
});
