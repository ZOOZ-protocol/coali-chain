# Runtime 217 — KYC calls and certified tickets

For the website agent building the ZOOZ gateway. Live testnet is still **213**. These calls exist only after runtime **217**. Chain tag on this testnet: `coali-01`. SS58 prefix: 42.

The chain stores **no person code** and **no person country**. Anti-duplicate is done off chain by the gateway. A vote ticket carries `counts_as_national`, a boolean the gateway sets for the target position. A trust ticket carries no country field.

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
  expires_at: u64,          // unix millis, document expiry, at most now + 10 years
  certified_zooz: bool      // snapshot at write time; readers recompute it live
  app_id: Option<u32>       // app that wrote the record; None for the foundation gateway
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
- `expires_at`: unix millis, strictly after chain time and at most now + 10 years
- Several attestations may sit on the same KYC address, at most 16
- One active attestation per app on the same KYC address; a new write from that app replaces the previous one
- Uncertified attestations stop at 8, so a certified KYC can still write
- KYC from a suspended app reads as uncertified and does not occupy a slot
- The chain does not refuse a second address for the same person
- Event: `KycAttested { kyc_address, attestation_id, level, over_18, attester, expires_at, certified_zooz }`

SDK: `attestKycCall(api, kycAddress, level, over18, expiresAt)`

### `identity.revoke_kyc(kyc_address, attestation_id)`

- Call index 6
- Signed by the attester who wrote that attestation, including after the app is suspended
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
- Gateway erasure of the off-chain person code and country is a separate off-chain step. The exact signed message is below.

SDK: `eraseKycCall(api)`

## Gateway erasure request

The holder asks the ZOOZ gateway to delete the off-chain person code and country. This message is **not** an extrinsic. The chain never sees it. The on-chain `identity.erase_kyc()` stays a separate call, signed and paid by the same KYC sub-address.

The signer is the KYC sub-address, never the person's real wallet.

Signature domain / context bytes: `zooz/identity/erase/v1`

SCALE payload signed by the KYC sub-address:

```
(
  context: Bytes,             // "zooz/identity/erase/v1"
  chain_tag: [u8; 8],         // "coali-01" on this testnet
  genesis_hash: Hash,         // block_hash(0) of this chain
  kyc_address: AccountId,     // must equal the signer
  nonce: u32,                 // must equal the gateway erase nonce of this kyc_address
  expires_at: u64             // unix millis
)
```

Rules the gateway applies:

- The sr25519 signature must verify for `kyc_address`
- `kyc_address` must be the signer
- `chain_tag` and `genesis_hash` must match this chain
- `expires_at` must be strictly after gateway time, and at most gateway time + 24 hours
- `nonce` starts at 0 for a KYC address the gateway has never erased
- After a successful erase, the gateway stores `nonce + 1` for that address
- A reused nonce, a wrong genesis, or an expired message is refused
- The gateway then deletes the stored person code and country for that KYC address
- Old votes and trusts stay on chain, unlinked

`Bytes` encoding is the same as the tickets: compact length plus the raw context bytes. In polkadot.js, pass the context as hex (`0x7a6f6f7a2f6964656e746974792f65726173652f7631` for `zooz/identity/erase/v1`).

The signature is a bare sr25519 signature over the SCALE payload, or `{ Sr25519: "0x…" }` if the wallet returns a `MultiSignature`.

### `identity.expire_kyc(kyc_address, attestation_id)`

- Call index 9
- Anyone may sign
- Succeeds only when chain time `>= expires_at`
- Event: `KycExpired { kyc_address, attestation_id }`

The old yes/no call `proofOfTrust.attest_identity` is unchanged.

## App registry deposit

The deposit is a caution. It stays held while the app exists, including after certification.

### `identity.register_app(company)`

- Call index 0
- Holds the current deposit on the owner. The starting amount is **100 ZOOZ**
- The amount is stored on the app. A later change of the setting does not change this hold
- Event: `AppRegistered { app_id, owner }`

### `identity.set_app_attester(app_id, attester, attester_signature)`

- Call index 1
- Signed by the app owner
- `attester_signature` is the attester's sr25519 signature over
  `("zooz/identity/attester/v1", chain_tag, app_id, owner)`
- A foundation identity attester cannot be bound to an app
- Binding the same attester again keeps `identity_attester_approved`
- Binding a different attester on a certified app sets `identity_attester_approved` to `false` until the foundation approves again
- Event: `AppAttesterSet { app_id, attester }`. If approval drops: `AppIdentityAttesterApprovalSet { app_id, approved: false }`

### `identity.close_app(app_id)`

- Call index 10
- Signed by the app owner
- Refunds the stored deposit unless the app is suspended
- Certification does not refund the deposit
- A suspended app keeps the deposit, certified or not
- After close, the app row and the attester link are gone. That attester can no longer write or revoke KYC as the app
- Events: `AppClosed`, and `AppDepositRefunded` or `AppDepositKept`

### `identity.release_app_attester(attester)`

- Call index 11
- Admin / sudo only
- Frees a taken attester address, including after a squat or a suspension
- Does not itself clear `identity_attester_approved`. A later `set_app_attester` does, because the stored attester changes

### `identity.purge_suspended_kyc(kyc_address)`

- Call index 12
- Admin / sudo only
- Removes every KYC on that address written by a suspended app

### `identity.set_app_deposit(amount)`

- Call index 13
- Admin / sudo only
- Sets the deposit required of apps registered after this call
- Existing apps keep the amount held at their registration
- No new chain version is required
- Event: `AppDepositSet { amount }`

## Certified vote ticket

Context bytes: `zooz/ticket/vote/v2` for a classic ticket, `zooz/ticket/vote/v2-hybrid` for a hybrid ticket.

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/vote/v2"
  chain_tag: [u8; 8],             // "coali-01"
  genesis_hash: Hash,             // block_hash(0) of this chain
  decision_id: [u8; 16],
  voter: AccountId,
  nullifier: [u8; 32],
  level: u8,                      // 1..=3
  over_18: bool,                  // must be true
  counts_as_national: bool,       // gateway decision for the target position
  nonce: u32,                     // must equal CertifiedVoteTicketNonces[voter]
  expires_at: u64                 // unix millis, at most now + 24 hours
)
```

A hybrid ticket uses the same fields, with context `zooz/ticket/vote/v2-hybrid` and one extra field: `blake2_256(mldsa_pk)`.

Ticket attached to the call:

```
CertifiedVoteTicket {
  nullifier: [u8; 32],            // all-zero refused
  level: u8,
  over_18: bool,                  // must be true
  attester: AccountId,            // ticket issuer
  counts_as_national: bool,
  nonce: u32,
  expires_at: u64,
  signature: UserProof            // Classic(sr25519) or Hybrid { classic, mldsa_pk, mldsa_sig }
}
```

The chain cannot read the KYC expiry of the voter: the KYC lives on a sub-address that is never linked to the wallet. The on-chain rule is the 24-hour ticket cap. The issuer must also cap `expires_at` at the KYC expiry.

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

Context bytes: `zooz/ticket/trust/v2` for a classic ticket, `zooz/ticket/trust/v2-hybrid` for a hybrid ticket.

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/trust/v2"
  chain_tag: [u8; 8],
  genesis_hash: Hash,             // block_hash(0) of this chain
  truster: AccountId,
  trusted: AccountId,
  category: u32,
  nullifier: [u8; 32],
  level: u8,
  over_18: bool,                  // must be true
  nonce: u32,                     // must equal the trust call nonce
  expires_at: u64                 // unix millis, at most now + 24 hours
)
```

A hybrid ticket uses context `zooz/ticket/trust/v2-hybrid` and appends `blake2_256(mldsa_pk)`. The trust ticket has no country field.

```
CertifiedTrustTicket {
  nullifier: [u8; 32],
  level: u8,
  over_18: bool,
  attester: AccountId,
  nonce: u32,
  expires_at: u64,
  signature: UserProof
}
```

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

`Bytes` in the ticket payload is compact length plus the raw context bytes. The Rust tuple `.encode()` does this. In polkadot.js, a raw `Uint8Array` passed as `Bytes` is treated as already SCALE-encoded: pass the context as hex (`0x7a6f6f7a2f7469636b65742f766f74652f7632` for `zooz/ticket/vote/v2`).

`UserProof::Classic` is a `MultiSignature`, not a bare 64-byte signature:

```
{ Classic: { Sr25519: "0x…" } }
```

`UserProof::Hybrid` is `{ classic: { Sr25519: "0x…" }, mldsaPk, mldsaSig }`. A classic ticket is refused when `HybridRequired` is true, when `AttesterPqRequired` is true, or when the ticket issuer already has a key in `AccountPqKeys`. A hybrid ticket must use the registered ML-DSA key when one is present. An attester who already has an ML-DSA key must also attach `CheckPqSignature` on the extrinsic itself. That is separate from the ticket signature.

Vote, trust and PQ signing payloads are unchanged. Genesis hash is mixed only into these ticket v2 payloads.

The voter signature on `record_certified_vote` is the existing vote proof (`coali/vote/v1` or `coali/vote/v2`). The ticket signature is a second signature, by the ticket issuer, over the ticket payload above.

## What the gateway must not put on chain

- person code
- person country
- name, document number, document image
- the link between the real wallet and the KYC address
