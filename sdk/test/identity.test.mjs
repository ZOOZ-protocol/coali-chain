import { test } from "node:test";
import assert from "node:assert/strict";
import {
  attestKycCall,
  countryCode,
  eraseKycCall,
  expireKycCall,
  revokeKycCall,
  setAppAttesterCall,
  gatewayVoteTotals,
  recordVoteByAppCall,
} from "../dist/identity.js";

function mockApi() {
  const calls = [];
  const identity = new Proxy(
    {},
    {
      get(_target, method) {
        return (...args) => {
          calls.push({ method: String(method), args });
          return { method: String(method), args };
        };
      },
    },
  );
  return { calls, api: { tx: { identity } } };
}

test("country codes are ISO alpha-2 uppercase", () => {
  assert.equal(countryCode("il"), "IL");
  assert.equal(countryCode(" FR "), "FR");
  assert.throws(() => countryCode("ISR"), /alpha-2/);
  assert.throws(() => countryCode("1L"), /alpha-2/);
});

test("attest KYC writes level, adult flag and expiry, without country or person code", () => {
  const { api, calls } = mockApi();
  attestKycCall(api, "5Kyc", 3, true, 1_800_000_000_000);
  assert.deepEqual(calls, [
    { method: "attestKyc", args: ["5Kyc", 3, true, 1_800_000_000_000] },
  ]);
  assert.throws(() => attestKycCall(api, "5Kyc", 4, true, 1), /level/);
});

test("revoke names the KYC address and the attestation id", () => {
  const { api, calls } = mockApi();
  revokeKycCall(api, "5Kyc", 2);
  expireKycCall(api, "5Kyc", 2);
  assert.deepEqual(calls, [
    { method: "revokeKyc", args: ["5Kyc", 2] },
    { method: "expireKyc", args: ["5Kyc", 2] },
  ]);
});

test("erase KYC is the holder call with no country and no person code", () => {
  const { api, calls } = mockApi();
  eraseKycCall(api);
  assert.deepEqual(calls, [{ method: "eraseKyc", args: [] }]);
});

test("setAppAttester carries the attester consent signature", () => {
  const { api, calls } = mockApi();
  setAppAttesterCall(api, 2, "5Attester", 1_800_003_600_000, "0xsig");
  assert.deepEqual(calls, [
    { method: "setAppAttester", args: [2, "5Attester", 1_800_003_600_000, "0xsig"] },
  ]);
});

test("gateway totals stay split and never add two gateways", () => {
  const out = gatewayVoteTotals([
    { gatewayId: 1, name: "A", votes: 300_000, threeV: 10 },
    { gatewayId: 2, name: "B", votes: 200_000, threeV: 4 },
  ]);
  assert.deepEqual(out.byGateway.map((g) => g.votes), [300_000, 200_000]);
  assert.equal(out.duplicatesPossibleBetweenGateways, true);
  assert.equal("votes" in out, false);
  assert.equal("total" in out, false);
});

test("recordVoteByApp is the unsigned app call", () => {
  const calls = [];
  const api = {
    tx: {
      coaliLedger: new Proxy(
        {},
        {
          get(_t, method) {
            return (...args) => {
              calls.push({ method: String(method), args });
              return { method: String(method), args };
            };
          },
        },
      ),
    },
  };
  recordVoteByAppCall(api, "0xabc", "5Voter", "0xcommit", "Direct");
  assert.deepEqual(calls, [
    { method: "recordVoteByApp", args: ["0xabc", "5Voter", "0xcommit", "Direct"] },
  ]);
});
