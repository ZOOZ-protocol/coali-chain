# Runtime 217 — KYC calls and certified tickets

For the website agent building the ZOOZ gateway. Live testnet is still **213**. These calls exist only after runtime **217**. Chain tag on this testnet: `coali-01`. SS58 prefix: 42.

The chain stores **no person code** and **no person country**. Anti-duplicate is done off chain by the gateway. `counts_for_country` on a ticket is the country the vote or trust counts for, not a stored KYC country.

Hybrid proofs stay optional while `HybridRequired` is false. Classic sr25519 is accepted.

## KYC storage

Map: `identity.kycAttestations(kyc_address) -> Vec<KycRecord>`

```
KycRecord {
  attestation_id: u32,      // starts at 0 on that address, then increments
                            // never resets, even after erase_kyc
  level: u8,                // 1, 2 or 3
  over_18: bool,
  attester: AccountId,
  attested_at: u64,         // unix millis
  expires_at: u64,          // unix millis, document expiry
  certified_zooz: bool      // true if the attester is a gateway identity attester
                            // or an approved app attester with identity_attester_approved
}
```

No country field. No person code field.

## KYC calls

All KYC writes are signed by the attester, except `erase_kyc` and `expire_kyc`.

### `identity.attest_kyc(kyc_address, level, over_18, expires_at)`

- Call index 5
- `kyc_address`: dedicated KYC sub-address, never the person's wallet
- `level`: 1, 2 or 3
- `over_18`: bool
- `expires_at`: unix millis, must be strictly after chain time
- Several attestations may sit on the same KYC address, at most 16
- Uncertified attestations stop at 8, so a certified KYC can still write
- The chain does not refuse a second address for the same person
- Event: `KycAttested { kyc_address, attestation_id, level, over_18, attester, expires_at, certified_zooz }`

SDK: `attestKycCall(api, kycAddress, level, over18, expiresAt)`

### `identity.revoke_kyc(kyc_address, attestation_id)`

- Call index 6
- Signed by the attester who wrote that attestation
- Event: `KycRevoked { kyc_address, attestation_id, attester }`

### `identity.force_revoke_kyc(kyc_address, attestation_id)`

- Call index 7
- Admin / sudo only

### `identity.erase_kyc()`

- Call index 8
- Signed by the KYC sub-address holder
- Removes every attestation on that address
- `attestation_id` keeps counting; the next write does not reuse an old id
- Old votes and trusts stay; they are not linked back to the KYC address
- Event: `KycErased { kyc_address }`
- Gateway erasure of the off-chain person code and country is a separate off-chain step

SDK: `eraseKycCall(api)`

### `identity.expire_kyc(kyc_address, attestation_id)`

- Call index 9
- Anyone may sign
- Succeeds only when chain time `>= expires_at`
- Event: `KycExpired { kyc_address, attestation_id }`

The old yes/no call `proofOfTrust.attest_identity` is unchanged.

## App registry deposit

### `identity.register_app(company)`

- Call index 0
- Holds **100 ZOOZ** on the owner. This deposit is only for registering an app
- Refunded when the owner calls `close_app`, or when the app becomes certified (`Approved` and `identity_attester_approved`)
- Kept if the app is `Suspended`

### `identity.close_app(app_id)`

- Call index 10
- Signed by the app owner
- Refunds the deposit unless the app is suspended

## Certified vote ticket

Context bytes: `zooz/ticket/vote/v1`

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/vote/v1"
  chain_tag: [u8; 8],             // "coali-01"
  decision_id: [u8; 16],
  voter: AccountId,
  nullifier: [u8; 32],
  level: u8,                      // 1..=3
  over_18: bool,                  // must be true
  counts_for_country: Option<[u8; 2]>  // ISO alpha-2 uppercase, or None
)
```

Ticket attached to the call:

```
CertifiedVoteTicket {
  nullifier: [u8; 32],            // all-zero refused
  level: u8,
  over_18: bool,                  // must be true
  attester: AccountId,            // ticket issuer
  counts_for_country: Option<[u8; 2]>,
  signature: UserProof            // Classic(sr25519) or Hybrid { classic, mldsa_pk, mldsa_sig }
}
```

### `coaliLedger.record_certified_vote(decision_id, voter, commitment, kind, voter_signature, ticket)`

- Call index 15
- Signed by the ledger attester that registered the decision
- The voter still signs the existing vote payload (`coali/vote/v1` or `coali/vote/v2`)
- The ticket issuer must be a certified ticket issuer
- The same nullifier cannot be used twice on that decision (`NullifierUsed`)
- The vote increments **only** `certifiedVoteCount`. It does not increment `uncertifiedVoteCount`
- `record_vote` stays available for relayers and increments **only** `uncertifiedVoteCount`

Level weights, in thousandths: L3 = 1000, L2 = 800, L1 = 600.

## Certified trust ticket

Context bytes: `zooz/ticket/trust/v1`

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/trust/v1"
  chain_tag: [u8; 8],
  truster: AccountId,
  trusted: AccountId,
  category: u32,
  nullifier: [u8; 32],
  level: u8,
  over_18: bool,                  // must be true
  counts_for_country: Option<[u8; 2]>
)
```

Ticket fields are the same as the vote ticket.

### `coaliLedger.record_certified_trust(truster, trusted, category, action, nonce, truster_signature, ticket)`

- Call index 16
- `ticket` is required on `Give`, omitted on `Revoke`
- A certified trust increments **only** `certifiedCategoryUse`
- `record_trust` stays available for relayers and increments **only** `uncertifiedCategoryUse`

## End date

### `coaliLedger.change_ends_at(decision_id, ends_at)`

- Call index 17
- Signed by the ledger attester that registered the decision
- Allowed only while `voteCount == 0`
- After the first vote: `EndDateLocked`
- `ends_at` must still satisfy the minimum voting period

## Relayer path that must keep working

These calls are unchanged:

- `coaliLedger.register_decision`
- `coaliLedger.record_vote`
- `coaliLedger.record_trust`
- `coaliLedger.publish_snapshot`

Existing votes and trusts migrate into the uncertified counts. Certified counts start empty.

## Encoding notes for the gateway

`Bytes` in the ticket payload is compact length plus the raw context bytes. The Rust tuple `.encode()` does this. In polkadot.js, a raw `Uint8Array` passed as `Bytes` is treated as already SCALE-encoded: pass the context as hex (`0x7a6f6f7a2f7469636b65742f766f74652f7631` for `zooz/ticket/vote/v1`).

`UserProof::Classic` is a `MultiSignature`, not a bare 64-byte signature:

```
{ Classic: { Sr25519: "0x…" } }
```

`UserProof::Hybrid` is `{ classic: { Sr25519: "0x…" }, mldsaPk, mldsaSig }`. Classic is accepted while `HybridRequired` is false. An attester who already has an ML-DSA key must attach `CheckPqSignature` on the extrinsic itself. That is separate from the ticket signature.

The voter signature on `record_certified_vote` is the existing vote proof (`coali/vote/v1` or `coali/vote/v2`). The ticket signature is a second signature, by the ticket issuer, over the ticket payload above.

## What the gateway must not put on chain

- person code
- person country
- name, document number, document image
- the link between the real wallet and the KYC address
