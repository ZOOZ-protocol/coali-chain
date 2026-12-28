//! # Coali ledger
//!
//! Proof ledger for the Coali board protocol (`docs/protocol/coali-trust-protocol.md`
//! in the Popolitica repository). Tallies are computed off-chain; this pallet records
//! what is needed to verify them:
//!
//! - decisions: an id, the clear question and options, the time voting ends and the number
//!   of eligible voters the app declares (it can only raise it, publicly),
//! - one vote commitment per voter address and decision, signed by the voter, at most the
//!   declared number of eligible voters, chained into an on-chain vote log,
//! - trust given or revoked between trust addresses, signed by the truster, in a category: a
//!   domain (economy, justice…), counted across every app, or a position (prime minister…),
//!   counted per app since a position belongs to the country or community of the app,
//! - successive result snapshots: clear totals that must add up to the votes recorded on
//!   chain, the vote log at that point and a Merkle root of the votes. The final one closes
//!   the decision, and cannot come before voting ends.
//!
//! Only accounts registered as attesters (approved apps) can submit extrinsics, and only the
//! attester that registered a decision can write to it. An attester vouches that the voter
//! is eligible; the voter signature proves the voter key holder agreed. No personal data is
//! stored: ids are opaque, votes are commitments.
//!
//! Decisions registered before runtime 204 have no end time, voter cap or vote log; their
//! text and totals were published separately (`publish_content`, `publish_totals`).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub use pallet::*;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;

pub mod catalog;
pub mod migrations;
pub mod weights;
pub use catalog::CATALOG_POSITIONS;
pub use weights::WeightInfo;

/// Opaque decision id (the Popolitica decision UUID bytes).
pub type DecisionId = [u8; 16];
/// 32-byte hash (blake2-256 unless stated otherwise).
pub type Hash32 = [u8; 32];

/// Max size of a category key (`economy`, `prime_minister`…).
pub type MaxCategoryKeyLen = frame_support::traits::ConstU32<32>;

/// The common category list (`docs/CATEGORIES.md`), seeded by the v1 -> v2 migration:
/// (id, key, domain of a position). Ids are the ones Popolitica already used on chain.
pub const DEFAULT_CATEGORIES: &[(u32, &[u8], Option<u32>)] = &[
	(1, b"economy", None),
	(2, b"security", None),
	(3, b"education", None),
	(4, b"health", None),
	(5, b"justice", None),
	(6, b"environment", None),
	(7, b"transport", None),
	(8, b"housing", None),
	(9, b"technology", None),
	(10, b"agriculture", None),
	(11, b"energy", None),
	(12, b"culture", None),
	(13, b"sports", None),
	(14, b"tourism", None),
	(15, b"science", None),
	(16, b"media", None),
	(17, b"welfare", None),
	(18, b"interior", None),
	(19, b"foreign", None),
	(20, b"family", None),
	(21, b"general", None),
	(22, b"politics", None),
	(23, b"ai", None),
	(24, b"prime_minister", Some(22)),
	(25, b"supreme_court_president", Some(5)),
	(26, b"supreme_court_justice", Some(5)),
	(27, b"attorney_general", Some(5)),
	(28, b"state_attorney", Some(5)),
	(29, b"justice_minister", Some(5)),
	(30, b"public_diplomacy", None),
	(31, b"national_hasbara_head", Some(30)),
	(32, b"foreign_minister", Some(19)),
	(33, b"un_ambassador", Some(19)),
	(34, b"us_ambassador", Some(19)),
	(35, b"diaspora_minister", Some(19)),
	(36, b"army_spokesperson", Some(2)),
];

/// Country of the original 12 positions (ids 24-36). They are Israeli state posts.
pub const DEFAULT_POSITION_COUNTRY: [u8; 2] = *b"IL";

/// Max size of a certified app version stored on a vote or trust.
pub type MaxAppVersionLen = frame_support::traits::ConstU32<32>;
/// Max size of a decision's canonical JSON content (question and options).
pub type MaxContentLen = frame_support::traits::ConstU32<8192>;
/// Max size of a snapshot's canonical JSON totals ({ option id: votes }).
pub type MaxTotalsLen = frame_support::traits::ConstU32<2048>;

fn blake2_256(data: &[u8]) -> Hash32 {
	<sp_runtime::traits::BlakeTwo256 as sp_runtime::traits::Hash>::hash(data).0
}

pub const VOTE_CONTEXT: &[u8] = b"coali/vote/v1";
pub const TRUST_CONTEXT: &[u8] = b"coali/trust/v1";
/// Hybrid vote context: same vote fields as v1, plus `blake2_256(mldsa_pk)`.
pub const VOTE_CONTEXT_V2: &[u8] = b"coali/vote/v2";
/// Hybrid trust context: same trust fields as v1, plus `blake2_256(mldsa_pk)`.
pub const TRUST_CONTEXT_V2: &[u8] = b"coali/trust/v2";
pub const VOTE_LOG_CONTEXT: &[u8] = b"coali/votelog/v1";
/// Ticket signed by a certified identity attester for one vote.
pub const CERTIFIED_VOTE_TICKET_CONTEXT: &[u8] = b"zooz/ticket/vote/v2";
/// Hybrid certified vote ticket: v2 fields plus `blake2_256(mldsa_pk)`.
pub const CERTIFIED_VOTE_TICKET_CONTEXT_HYBRID: &[u8] = b"zooz/ticket/vote/v2-hybrid";
/// Ticket signed by a certified identity attester for one trust.
pub const CERTIFIED_TRUST_TICKET_CONTEXT: &[u8] = b"zooz/ticket/trust/v2";
/// Hybrid certified trust ticket: v2 fields plus `blake2_256(mldsa_pk)`.
pub const CERTIFIED_TRUST_TICKET_CONTEXT_HYBRID: &[u8] = b"zooz/ticket/trust/v2-hybrid";
/// Merkle scheme of snapshots published from runtime 204: leaf = blake2(0x00 ‖ voter ‖
/// commitment), node = blake2(0x01 ‖ left ‖ right). Older snapshots used version 1 (no prefix).
pub const MERKLE_VERSION: u8 = 2;

/// ML-DSA-65 (FIPS 204) public key size.
pub const ML_DSA_65_PK_LEN: usize = fips204::ml_dsa_65::PK_LEN;
/// ML-DSA-65 (FIPS 204) signature size.
pub const ML_DSA_65_SIG_LEN: usize = fips204::ml_dsa_65::SIG_LEN;

/// Verify an ML-DSA-65 signature over `message` (empty NIST context).
pub fn verify_ml_dsa_65(
	pk_bytes: &[u8; ML_DSA_65_PK_LEN],
	sig: &[u8; ML_DSA_65_SIG_LEN],
	message: &[u8],
) -> bool {
	use fips204::traits::{SerDes, Verifier};
	let Ok(pk) = fips204::ml_dsa_65::PublicKey::try_from_bytes(*pk_bytes) else {
		return false;
	};
	pk.verify(message, sig, &[])
}

/// Trust an account receives, read by the proof-of-trust validator selection.
pub trait TrustScore<AccountId> {
	/// Number of distinct accounts trusting `who`, in any category.
	fn trust_received(who: &AccountId) -> u32;
	/// Distinct accounts trusting `who`, in any category.
	fn trusters_of(who: &AccountId) -> alloc::vec::Vec<AccountId>;
	/// Distinct accounts that `who` trusts, in any category.
	fn trusted_by(who: &AccountId) -> alloc::vec::Vec<AccountId>;
}

/// Told when the first trust from `truster` to `trusted` appears (in any category) and when the
/// last one goes.
pub trait OnTrustChanged<AccountId> {
	fn pair_added(truster: &AccountId, trusted: &AccountId);
	fn pair_removed(truster: &AccountId, trusted: &AccountId);
}

impl<AccountId> OnTrustChanged<AccountId> for () {
	fn pair_added(_: &AccountId, _: &AccountId) {}
	fn pair_removed(_: &AccountId, _: &AccountId) {}
}

/// Told when an attester is removed, so that what it vouched for elsewhere can be withdrawn.
pub trait OnAttesterRemoved<AccountId> {
	fn attester_removed(who: &AccountId);
}

impl<AccountId> OnAttesterRemoved<AccountId> for () {
	fn attester_removed(_: &AccountId) {}
}

impl<T: Config> TrustScore<T::AccountId> for Pallet<T> {
	fn trust_received(who: &T::AccountId) -> u32 {
		TrustReceived::<T>::get(who)
	}
	fn trusters_of(who: &T::AccountId) -> alloc::vec::Vec<T::AccountId> {
		TrustPairs::<T>::iter_key_prefix(who).collect()
	}
	fn trusted_by(who: &T::AccountId) -> alloc::vec::Vec<T::AccountId> {
		let mut out: alloc::vec::Vec<T::AccountId> =
			TrustEdges::<T>::iter_key_prefix((who,)).map(|(trusted, _)| trusted).collect();
		out.sort();
		out.dedup();
		out
	}
}

/// Origin check: a signed origin from a registered attester.
pub struct EnsureAttester<T>(core::marker::PhantomData<T>);

impl<T: Config> frame_support::traits::EnsureOrigin<T::RuntimeOrigin> for EnsureAttester<T> {
	type Success = T::AccountId;

	fn try_origin(o: T::RuntimeOrigin) -> Result<T::AccountId, T::RuntimeOrigin> {
		match frame_system::ensure_signed(o.clone()) {
			Ok(who) if Attesters::<T>::contains_key(&who) => Ok(who),
			_ => Err(o),
		}
	}

	#[cfg(feature = "runtime-benchmarks")]
	fn try_successful_origin() -> Result<T::RuntimeOrigin, ()> {
		Err(())
	}
}

/// Parses canonical totals JSON, `{"<option id>":<votes>,...}` with keys in strictly increasing
/// byte order, no spaces, printable ASCII keys without `"` or `\\`, and integers without leading
/// zeros: the output of the protocol's canonical JSON for a tally. Returns (option, votes) pairs.
pub fn parse_tally(json: &[u8]) -> Option<alloc::vec::Vec<(&[u8], u64)>> {
	let mut out = alloc::vec::Vec::new();
	let mut i = 0usize;
	let next = |i: &mut usize| -> Option<u8> {
		let c = *json.get(*i)?;
		*i += 1;
		Some(c)
	};
	if next(&mut i)? != b'{' {
		return None;
	}
	if json.get(i) == Some(&b'}') {
		return (i + 1 == json.len()).then_some(out);
	}
	loop {
		if next(&mut i)? != b'"' {
			return None;
		}
		let start = i;
		loop {
			match next(&mut i)? {
				b'"' => break,
				b'\\' => return None,
				0x20..=0x7e => {},
				_ => return None,
			}
		}
		let key = &json[start..i - 1];
		if key.is_empty() || out.last().is_some_and(|(p, _): &(&[u8], u64)| *p >= key) {
			return None;
		}
		if next(&mut i)? != b':' {
			return None;
		}
		let digits = i;
		let mut value: u64 = 0;
		while let Some(c @ b'0'..=b'9') = json.get(i).copied() {
			value = value.checked_mul(10)?.checked_add((c - b'0') as u64)?;
			i += 1;
		}
		let len = i - digits;
		if len == 0 || (len > 1 && json[digits] == b'0') {
			return None;
		}
		out.push((key, value));
		match next(&mut i)? {
			b',' => continue,
			b'}' => return (i == json.len()).then_some(out),
			_ => return None,
		}
	}
}

/// Sum of the votes in canonical totals JSON (see `parse_tally`).
pub fn parse_totals(json: &[u8]) -> Option<u64> {
	parse_tally(json)?.iter().try_fold(0u64, |sum, (_, n)| sum.checked_add(*n))
}

/// Vote commitment, as computed by the app: blake2_256("coali/commit/v1|<uuid>|<option>|<salt hex>"),
/// where <uuid> is the decision id in lowercase 8-4-4-4-12 form.
pub fn commitment_of(decision_id: &DecisionId, option: &[u8], salt_hex: &[u8]) -> Hash32 {
	const HEX: &[u8; 16] = b"0123456789abcdef";
	let mut buf = alloc::vec::Vec::with_capacity(16 + 36 + option.len() + salt_hex.len() + 2);
	buf.extend_from_slice(b"coali/commit/v1|");
	for (i, b) in decision_id.iter().enumerate() {
		if matches!(i, 4 | 6 | 8 | 10) {
			buf.push(b'-');
		}
		buf.push(HEX[(b >> 4) as usize]);
		buf.push(HEX[(b & 15) as usize]);
	}
	buf.push(b'|');
	buf.extend_from_slice(option);
	buf.push(b'|');
	buf.extend_from_slice(salt_hex);
	blake2_256(&buf)
}

/// Option id of a revealed vote.
pub type MaxOptionLen = frame_support::traits::ConstU32<64>;
/// Salt of a revealed vote, as 64 lowercase hex characters.
pub type SaltHex = [u8; 64];

#[frame_support::pallet]
pub mod pallet {
	use super::*;
	use alloc::vec::Vec;
	use frame_support::{
		pallet_prelude::*,
		traits::{Contains, UnixTime},
	};
	use frame_system::pallet_prelude::*;
	use sp_runtime::traits::{IdentifyAccount, Verify};

	#[derive(
		Encode, Decode, DecodeWithMemTracking, Clone, Copy, PartialEq, Eq, Debug, TypeInfo,
		MaxEncodedLen,
	)]
	pub enum VoteKind {
		/// The voter chose the option.
		Direct,
		/// Deduced from the voter's board, then confirmed or past its change window.
		Inferred,
	}

	#[derive(
		Encode, Decode, DecodeWithMemTracking, Clone, Copy, PartialEq, Eq, Debug, TypeInfo,
		MaxEncodedLen,
	)]
	pub enum TrustAction {
		Give,
		Revoke,
	}

	/// ML-DSA-65 public key bytes (heap-backed so `RuntimeCall` stays under 1 KiB).
	pub type MlDsa65Public = BoundedVec<u8, ConstU32<{ ML_DSA_65_PK_LEN as u32 }>>;
	/// ML-DSA-65 signature bytes.
	pub type MlDsa65Signature = BoundedVec<u8, ConstU32<{ ML_DSA_65_SIG_LEN as u32 }>>;

	/// Voter / truster proof for ledger calls.
	///
	/// - `Classic`: legacy sr25519 (or `MultiSignature`) over the v1 payload.
	/// - `Hybrid`: sr25519 + ML-DSA-65 over the same v2 payload (fields + `blake2_256(mldsa_pk)`).
	#[derive(
		Encode, Decode, DecodeWithMemTracking, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen,
	)]
	pub enum UserProof<ClassicSig> {
		Classic(ClassicSig),
		Hybrid {
			classic: ClassicSig,
			mldsa_pk: MlDsa65Public,
			mldsa_sig: MlDsa65Signature,
		},
	}

	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct DecisionInfo<AccountId, BlockNumber> {
		pub content_hash: Hash32,
		pub category: u32,
		pub registered_by: AccountId,
		pub registered_at: BlockNumber,
		pub closed: bool,
	}

	/// Rules of a decision registered from runtime 204.
	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct DecisionRules {
		/// Unix time (ms) when voting ends; no final snapshot before. `None`: no end set.
		pub ends_at: Option<u64>,
		/// Eligible voters declared by the app; no more votes than this are accepted.
		pub max_voters: u32,
		/// Minimum KYC level required to vote. `None`: open.
		pub min_kyc_level: Option<u8>,
		/// When true, only a vote with all three V green is accepted.
		pub require_three_v: bool,
	}

	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct VoteRecord<BlockNumber> {
		pub commitment: Hash32,
		pub kind: VoteKind,
		pub recorded_at: BlockNumber,
	}

	/// Certified ticket attached to one vote. No KYC address, no person code, no person country.
	#[derive(Encode, Decode, DecodeWithMemTracking, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct CertifiedVoteTicket<AccountId, Signature> {
		pub nullifier: Hash32,
		pub level: u8,
		pub over_18: bool,
		pub attester: AccountId,
		/// True when the gateway counted this vote as national for the target position.
		pub counts_as_national: bool,
		/// KYC gateway that issued the ticket. `0` when the issuer is an approved app.
		pub gateway_id: u32,
		/// One-time counter. Must equal `CertifiedVoteTicketNonces[voter]`.
		pub nonce: u32,
		/// Unix millis. At most 24 hours from chain time.
		pub expires_at: u64,
		pub signature: UserProof<Signature>,
	}

	/// Certified ticket attached to one trust.
	#[derive(Encode, Decode, DecodeWithMemTracking, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct CertifiedTrustTicket<AccountId, Signature> {
		pub nullifier: Hash32,
		pub level: u8,
		pub over_18: bool,
		pub attester: AccountId,
		/// KYC gateway that issued the ticket. `0` when the issuer is an approved app.
		pub gateway_id: u32,
		/// One-time counter. Must equal the trust call nonce (`TrustNonces[truster]`).
		pub nonce: u32,
		/// Unix millis. At most 24 hours from chain time.
		pub expires_at: u64,
		pub signature: UserProof<Signature>,
	}

	/// Stored 3 V tags of one vote. The ticket signature is not kept.
	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct CertifiedVoteRecord<AccountId> {
		pub nullifier: Hash32,
		pub level: u8,
		pub over_18: bool,
		pub attester: AccountId,
		pub counts_as_national: bool,
		pub gateway_id: u32,
		pub person_signed: bool,
		pub app_version: BoundedVec<u8, MaxAppVersionLen>,
	}

	/// Stored 3 V tags of one trust.
	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct CertifiedTrustRecord<AccountId> {
		pub nullifier: Hash32,
		pub level: u8,
		pub over_18: bool,
		pub attester: AccountId,
		pub gateway_id: u32,
		pub person_signed: bool,
		pub app_version: BoundedVec<u8, MaxAppVersionLen>,
	}

	/// Gateway registry and app person-sign certification, read by the 3 V checks.
	pub trait ThreeVLookup<AccountId> {
		/// Approved gateway: signing key and anti-duplicate kind.
		fn approved_gateway(id: u32) -> Option<(AccountId, u8)>;
		fn gateway_id_of(key: &AccountId) -> Option<u32>;
		fn person_sign_version(app: &AccountId) -> Option<alloc::vec::Vec<u8>>;
	}

	impl<AccountId> ThreeVLookup<AccountId> for () {
		fn approved_gateway(_id: u32) -> Option<(AccountId, u8)> {
			None
		}
		fn gateway_id_of(_key: &AccountId) -> Option<u32> {
			None
		}
		fn person_sign_version(_app: &AccountId) -> Option<alloc::vec::Vec<u8>> {
			None
		}
	}

	/// Lets a benchmark mark an account as a certified ticket issuer.
	pub trait BenchmarkHelper<AccountId> {
		fn allow_ticket_issuer(who: &AccountId);
		/// Approve `who` as a KYC gateway and return its id. Worst-case 3 V path.
		fn approve_gateway(who: &AccountId) -> u32;
		/// Certify person-sign for the app that registers the decision.
		fn certify_person_sign(app: &AccountId);
		/// Mark `who` as identity-verified so a trust writes `VerifiedTrust`.
		fn mark_verified(who: &AccountId);
	}

	impl<AccountId> BenchmarkHelper<AccountId> for () {
		fn allow_ticket_issuer(_who: &AccountId) {}
		fn approve_gateway(_who: &AccountId) -> u32 {
			0
		}
		fn certify_person_sign(_app: &AccountId) {}
		fn mark_verified(_who: &AccountId) {}
	}

	/// Registered ML-DSA key and mandatory PQ flag for certified ticket issuers.
	pub trait CertifiedTicketPq<AccountId> {
		fn registered_mldsa(who: &AccountId) -> Option<[u8; ML_DSA_65_PK_LEN]>;
		fn attester_pq_required() -> bool;
	}

	impl<AccountId> CertifiedTicketPq<AccountId> for () {
		fn registered_mldsa(_who: &AccountId) -> Option<[u8; ML_DSA_65_PK_LEN]> {
			None
		}
		fn attester_pq_required() -> bool {
			false
		}
	}

	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct SnapshotInfo<BlockNumber> {
		pub merkle_root: Hash32,
		pub totals_hash: Hash32,
		pub is_final: bool,
		pub published_at: BlockNumber,
	}

	#[derive(
		Encode, Decode, DecodeWithMemTracking, Clone, Copy, PartialEq, Eq, Debug, TypeInfo,
		MaxEncodedLen,
	)]
	pub enum CategoryKind {
		/// A field of expertise, the same in every country: its trust is counted across apps.
		Domain,
		/// A post one runs for (prime minister…), within a domain; its trust is counted per app.
		Position,
	}

	/// ISO 3166-1 alpha-2, uppercase ASCII. Written on a position; never on a domain.
	pub type Country = [u8; 2];

	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct CategoryInfo {
		pub kind: CategoryKind,
		/// The domain of a position (`None` for a domain).
		pub domain: Option<u32>,
		pub key: BoundedVec<u8, MaxCategoryKeyLen>,
		/// Country of a position. `None` on a domain, and on a position migrated from before
		/// the country was stored. New positions must name a country.
		pub country: Option<Country>,
	}

	/// One vote opened after the decision closed: its option and salt, checked against the
	/// commitment recorded at voting time.
	#[derive(Encode, Decode, DecodeWithMemTracking, Clone, PartialEq, Eq, Debug, TypeInfo)]
	pub struct Reveal<AccountId> {
		pub voter: AccountId,
		pub option: BoundedVec<u8, MaxOptionLen>,
		pub salt: SaltHex,
	}

	/// Result of the chain's own count, once every vote of a closed decision was revealed.
	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct Recount {
		/// The final totals published by the app equal the chain's count, option by option.
		pub matches: bool,
		pub votes: u32,
	}

	/// What the chain itself checked when a snapshot was published (runtime 204 and later).
	#[derive(Encode, Decode, Clone, PartialEq, Eq, Debug, TypeInfo, MaxEncodedLen)]
	pub struct SnapshotProof {
		/// Votes recorded on chain for the decision; the totals add up to this.
		pub vote_count: u32,
		/// The decision's vote log at that point (`None` for decisions registered before 204).
		pub vote_log: Option<Hash32>,
		/// Merkle scheme of `merkle_root` (see `MERKLE_VERSION`).
		pub merkle_version: u8,
	}

	/// 1: the storage layout of runtime 204; 2: categories and trust counted per category
	/// (runtime 207); 3: positions carry a country; 4: lookup registry and IL on the
	/// original 12 positions. The public catalog is added afterwards in sudo batches.
	/// 5: existing votes and trusts enter the uncertified counts (runtime 217).
	/// 6: 3 V records, decision requirements, `ThreeVVoteCount`.
	/// See `migrations`.
	pub(crate) const STORAGE_VERSION: StorageVersion = StorageVersion::new(6);

	#[pallet::pallet]
	#[pallet::storage_version(STORAGE_VERSION)]
	pub struct Pallet<T>(_);

	#[pallet::config]
	pub trait Config: frame_system::Config {
		/// Origin allowed to add and remove attesters.
		type AdminOrigin: EnsureOrigin<Self::RuntimeOrigin>;
		/// Signature scheme of voter and truster keys.
		type Signature: Verify<Signer = Self::Signer> + Parameter;
		type Signer: IdentifyAccount<AccountId = Self::AccountId>;
		/// Domain separator included in every signed payload, unique per network.
		#[pallet::constant]
		type ChainTag: Get<[u8; 8]>;
		/// Current time, to enforce decision end times.
		type Time: UnixTime;
		/// Publishes the electorate of each app (identity attesters, a key apart from the apps'
		/// relayers); it caps the voters an app can declare for a decision.
		type ElectorateOrigin: EnsureOrigin<Self::RuntimeOrigin, Success = Self::AccountId>;
		/// Shortest voting period from registration (or from rules set on an older decision), ms.
		#[pallet::constant]
		type MinVotingPeriod: Get<u64>;
		/// How long after the end votes are still accepted (votes deduced from a board become
		/// official at the end and reach the chain shortly after), ms.
		#[pallet::constant]
		type VoteGrace: Get<u64>;
		/// Votes revealed per call.
		#[pallet::constant]
		type MaxRevealsPerCall: Get<u32>;
		/// `record_trust` calls one attester may land in a single block (runtime 209).
		#[pallet::constant]
		type MaxTrustsPerBlock: Get<u32>;
		/// Share of the normal-class block weight that `record_trust` may use in one block.
		type TrustBlockQuota: Get<sp_runtime::Perbill>;
		/// Minimum time between two changes of the same (truster, trusted, category), unix ms.
		#[pallet::constant]
		type TrustChangePeriod: Get<u64>;
		type OnTrustChanged: OnTrustChanged<Self::AccountId>;
		type OnAttesterRemoved: OnAttesterRemoved<Self::AccountId>;
		/// Gateway and approved identity attesters allowed to sign certified tickets.
		type IsCertifiedTicketIssuer: Contains<Self::AccountId>;
		/// PQ keys of ticket issuers. `()` disables the check (pallet tests).
		type CertifiedTicketPq: CertifiedTicketPq<Self::AccountId>;
		/// Longest ticket lifetime from chain time. 24 hours on runtime 217.
		#[pallet::constant]
		type MaxTicketTtl: Get<u64>;
		type ThreeV: ThreeVLookup<Self::AccountId>;
		type BenchmarkHelper: BenchmarkHelper<Self::AccountId>;
		type WeightInfo: WeightInfo;
	}

	#[pallet::storage]
	pub type Attesters<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, (), OptionQuery>;

	#[pallet::storage]
	pub type Decisions<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		DecisionId,
		DecisionInfo<T::AccountId, BlockNumberFor<T>>,
		OptionQuery,
	>;

	/// End time and voter cap of decisions registered from runtime 204.
	#[pallet::storage]
	pub type DecisionRulesOf<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, DecisionRules, OptionQuery>;

	#[pallet::storage]
	pub type Votes<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Blake2_128Concat,
		T::AccountId,
		VoteRecord<BlockNumberFor<T>>,
		OptionQuery,
	>;

	#[pallet::storage]
	pub type VoteCount<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Certified ZOOZ votes of a decision. Exclusive of `UncertifiedVoteCount`.
	#[pallet::storage]
	pub type CertifiedVoteCount<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Uncertified ZOOZ votes of a decision. Counted as written, never forced to 0.
	#[pallet::storage]
	pub type UncertifiedVoteCount<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Sum of certified vote weights, in thousandths.
	#[pallet::storage]
	pub type CertifiedVoteWeight<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u64, ValueQuery>;

	/// Votes of a decision whose three V were green when recorded.
	#[pallet::storage]
	pub type ThreeVVoteCount<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Certified votes whose ticket counts for the decision's position country.
	#[pallet::storage]
	pub type CertifiedNationalVoteCount<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Certified votes on a national decision that do not count for that country.
	#[pallet::storage]
	pub type CertifiedInternationalVoteCount<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// Next certified vote ticket nonce for one voter address.
	#[pallet::storage]
	pub type CertifiedVoteTicketNonces<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// Next catalog position index inspected by `seed_catalog_batch`.
	#[pallet::storage]
	pub type CatalogSeedCursor<T: Config> = StorageValue<_, u32, ValueQuery>;

	/// Certified tags of one vote. Absent on an uncertified vote.
	#[pallet::storage]
	pub type CertifiedVotes<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Blake2_128Concat,
		T::AccountId,
		CertifiedVoteRecord<T::AccountId>,
		OptionQuery,
	>;

	/// (decision, nullifier) already used by a certified vote.
	#[pallet::storage]
	pub type VoteNullifiers<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Blake2_128Concat,
		Hash32,
		(),
		OptionQuery,
	>;

	/// Running hash of the votes of a decision, in recording order:
	/// `log = blake2(VOTE_LOG_CONTEXT ‖ log ‖ voter ‖ commitment ‖ kind)`, starting from zero.
	/// Kept for decisions registered from runtime 204.
	#[pallet::storage]
	pub type VoteLog<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, Hash32, OptionQuery>;

	/// (truster, trusted, category) -> block of the trust.
	#[pallet::storage]
	pub type TrustEdges<T: Config> = StorageNMap<
		_,
		(
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Twox64Concat, u32>,
		),
		BlockNumberFor<T>,
		OptionQuery,
	>;

	/// Next expected trust nonce per truster (replay protection).
	#[pallet::storage]
	pub type TrustNonces<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// (trusted, truster) -> number of categories in which truster trusts trusted.
	#[pallet::storage]
	pub type TrustPairs<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		T::AccountId,
		Blake2_128Concat,
		T::AccountId,
		u32,
		ValueQuery,
	>;

	/// Number of distinct trusters of an account, whatever the category.
	#[pallet::storage]
	pub type TrustReceived<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// The category registry (`DEFAULT_CATEGORIES` at genesis or by the v1 -> v2 migration, then
	/// the admin origin). New trusts must name a registered category (runtime 208); trusts
	/// recorded before in an unregistered id were counted like domains and can still be revoked.
	#[pallet::storage]
	pub type Categories<T: Config> = StorageMap<_, Twox64Concat, u32, CategoryInfo, OptionQuery>;

	/// Direct lookup of a category by its uniqueness key: a domain is unique by key; a
	/// position is unique by (key, country). Duplicate checks read this map; they do not
	/// scan the registry.
	#[pallet::storage]
	pub type CategoryByKey<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		(CategoryKind, BoundedVec<u8, MaxCategoryKeyLen>, Option<Country>),
		u32,
		OptionQuery,
	>;

	/// Trusts currently recorded in a category (every app, every trusted address).
	#[pallet::storage]
	pub type CategoryUse<T: Config> = StorageMap<_, Twox64Concat, u32, u32, ValueQuery>;

	/// Certified ZOOZ trusts in a category. Exclusive of `UncertifiedCategoryUse`.
	#[pallet::storage]
	pub type CertifiedCategoryUse<T: Config> = StorageMap<_, Twox64Concat, u32, u32, ValueQuery>;

	/// Uncertified ZOOZ trusts in a category. Counted as written.
	#[pallet::storage]
	pub type UncertifiedCategoryUse<T: Config> = StorageMap<_, Twox64Concat, u32, u32, ValueQuery>;

	/// Certified tags of one trust edge. Absent on an uncertified trust.
	#[pallet::storage]
	pub type CertifiedTrusts<T: Config> = StorageNMap<
		_,
		(
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Twox64Concat, u32>,
		),
		CertifiedTrustRecord<T::AccountId>,
		OptionQuery,
	>;

	/// Nullifier already used by a certified trust. Scope is inside the HMAC.
	#[pallet::storage]
	pub type TrustNullifiers<T: Config> =
		StorageMap<_, Blake2_128Concat, Hash32, (), OptionQuery>;

	/// (trusted, domain) -> distinct trusters of `trusted` in that domain, through any app.
	#[pallet::storage]
	pub type TrustReceivedIn<T: Config> =
		StorageDoubleMap<_, Blake2_128Concat, T::AccountId, Twox64Concat, u32, u32, ValueQuery>;

	/// (trusted, app, position) -> distinct trusters of `trusted` for that position in that app.
	#[pallet::storage]
	pub type TrustReceivedFor<T: Config> = StorageNMap<
		_,
		(
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Twox64Concat, u32>,
		),
		u32,
		ValueQuery,
	>;

	/// (truster, trusted, position) -> the app (attester) that recorded a trust in a position,
	/// whose count it belongs to. Trusts in a domain have none.
	#[pallet::storage]
	pub type TrustEdgeApp<T: Config> = StorageNMap<
		_,
		(
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Twox64Concat, u32>,
		),
		T::AccountId,
		OptionQuery,
	>;

	/// (block, count) of successful `record_trust` calls by this attester in that block.
	#[pallet::storage]
	pub type TrustsByAttesterInBlock<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, (BlockNumberFor<T>, u32), ValueQuery>;

	/// (block, ref_time) consumed by successful `record_trust` calls in that block.
	#[pallet::storage]
	pub type TrustWeightInBlock<T: Config> = StorageValue<_, (BlockNumberFor<T>, u64), ValueQuery>;

	/// Unix ms of the last change of an edge. A second change before `TrustChangePeriod` is `TooSoon`.
	#[pallet::storage]
	pub type TrustChangedAt<T: Config> = StorageNMap<
		_,
		(
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Blake2_128Concat, T::AccountId>,
			NMapKey<Twox64Concat, u32>,
		),
		u64,
		OptionQuery,
	>;

	#[pallet::storage]
	pub type Snapshots<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Twox64Concat,
		u32,
		SnapshotInfo<BlockNumberFor<T>>,
		OptionQuery,
	>;

	/// Checks made by the chain on snapshots published from runtime 204.
	#[pallet::storage]
	pub type SnapshotProofs<T: Config> =
		StorageDoubleMap<_, Blake2_128Concat, DecisionId, Twox64Concat, u32, SnapshotProof, OptionQuery>;

	#[pallet::storage]
	pub type LatestSnapshot<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, u32, OptionQuery>;

	/// Electorate of an app (eligible voters), published by an identity attester. No decision of
	/// that app may declare more voters.
	#[pallet::storage]
	pub type Electorate<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// Votes of a closed decision already revealed.
	#[pallet::storage]
	pub type Revealed<T: Config> =
		StorageDoubleMap<_, Blake2_128Concat, DecisionId, Blake2_128Concat, T::AccountId, (), OptionQuery>;

	#[pallet::storage]
	pub type RevealedCount<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, u32, ValueQuery>;

	/// The chain's own count of revealed votes, per option.
	#[pallet::storage]
	pub type RevealedTally<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Blake2_128Concat,
		BoundedVec<u8, MaxOptionLen>,
		u32,
		ValueQuery,
	>;

	/// Set once every vote of a closed decision is revealed.
	#[pallet::storage]
	pub type RecountOf<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, Recount, OptionQuery>;

	/// Sequence number of a decision's final snapshot.
	#[pallet::storage]
	pub type FinalSnapshot<T: Config> = StorageMap<_, Blake2_128Concat, DecisionId, u32, OptionQuery>;

	/// Clear content of a decision, matching its `content_hash`.
	#[pallet::storage]
	pub type DecisionContent<T: Config> =
		StorageMap<_, Blake2_128Concat, DecisionId, BoundedVec<u8, MaxContentLen>, OptionQuery>;

	/// Clear totals of a snapshot, matching its `totals_hash`.
	#[pallet::storage]
	pub type SnapshotTotals<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		DecisionId,
		Twox64Concat,
		u32,
		BoundedVec<u8, MaxTotalsLen>,
		OptionQuery,
	>;

	/// When true, `record_vote` / `record_trust` require a hybrid proof. Default: false (classic
	/// sr25519 still accepted). Set by root via `set_hybrid_required`.
	#[pallet::storage]
	pub type HybridRequired<T: Config> = StorageValue<_, bool, ValueQuery>;

	#[pallet::genesis_config]
	#[derive(frame_support::DefaultNoBound)]
	pub struct GenesisConfig<T: Config> {
		pub attesters: Vec<T::AccountId>,
	}

	#[pallet::genesis_build]
	impl<T: Config> BuildGenesisConfig for GenesisConfig<T> {
		fn build(&self) {
			for who in &self.attesters {
				Attesters::<T>::insert(who, ());
			}
			for (id, key, domain) in DEFAULT_CATEGORIES {
				let kind = if domain.is_some() { CategoryKind::Position } else { CategoryKind::Domain };
				let key = BoundedVec::truncate_from(key.to_vec());
				let country = if domain.is_some() { Some(DEFAULT_POSITION_COUNTRY) } else { None };
				let info = CategoryInfo { kind, domain: *domain, key, country };
				Categories::<T>::insert(id, info.clone());
				Pallet::<T>::put_category_index(*id, &info);
			}
			for (id, key, domain, country) in CATALOG_POSITIONS {
				let key = BoundedVec::truncate_from(key.to_vec());
				let info = CategoryInfo {
					kind: CategoryKind::Position,
					domain: Some(*domain),
					key,
					country: Some(*country),
				};
				Categories::<T>::insert(id, info.clone());
				Pallet::<T>::put_category_index(*id, &info);
			}
		}
	}

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		AttesterAdded { who: T::AccountId },
		AttesterRemoved { who: T::AccountId },
		DecisionRegistered { decision_id: DecisionId, content_hash: Hash32, category: u32 },
		/// Rules of a decision registered from runtime 204 (also emitted when the cap is raised).
		DecisionRulesSet { decision_id: DecisionId, ends_at: Option<u64>, max_voters: u32 },
		VoteRecorded { decision_id: DecisionId, voter: T::AccountId, commitment: Hash32, kind: VoteKind },
		CertifiedVoteRecorded {
			decision_id: DecisionId,
			voter: T::AccountId,
			nullifier: Hash32,
			level: u8,
			counts_as_national: bool,
		},
		VoteThreeV {
			decision_id: DecisionId,
			voter: T::AccountId,
			nullifier: Hash32,
			level: u8,
			attester: T::AccountId,
			gateway_id: u32,
			person_signed: bool,
			counts_as_national: bool,
		},
		TrustThreeV {
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			nullifier: Hash32,
			level: u8,
			attester: T::AccountId,
			gateway_id: u32,
			person_signed: bool,
		},
		DecisionRequirementsSet {
			decision_id: DecisionId,
			min_kyc_level: Option<u8>,
			require_three_v: bool,
		},
		TrustRecorded {
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
		},
		CertifiedTrustRecorded {
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			nullifier: Hash32,
			level: u8,
		},
		SnapshotPublished {
			decision_id: DecisionId,
			seq: u32,
			merkle_root: Hash32,
			totals_hash: Hash32,
			is_final: bool,
		},
		/// Checked by the chain for snapshots published from runtime 204.
		SnapshotChecked {
			decision_id: DecisionId,
			seq: u32,
			vote_count: u32,
			vote_log: Option<Hash32>,
			merkle_version: u8,
		},
		ContentPublished { decision_id: DecisionId },
		TotalsPublished { decision_id: DecisionId, seq: u32 },
		ElectorateSet { app: T::AccountId, voters: u32 },
		VotesRevealed { decision_id: DecisionId, count: u32 },
		/// Every vote revealed: the chain's count, compared with the final totals.
		ResultRecounted { decision_id: DecisionId, votes: u32, matches: bool },
		CategorySet { id: u32, kind: CategoryKind, domain: Option<u32>, country: Option<Country> },
		/// A sudo batch inserted this many catalog positions.
		CatalogBatchSeeded { added: u32 },
		/// Root toggled whether hybrid (sr25519 + ML-DSA-65) proofs are mandatory.
		HybridRequiredSet { required: bool },
	}

	#[pallet::error]
	pub enum Error<T> {
		NotAttester,
		AttesterExists,
		UnknownAttester,
		DecisionExists,
		UnknownDecision,
		DecisionClosed,
		AlreadyVoted,
		BadVoterSignature,
		BadTrusterSignature,
		BadTrustNonce,
		SelfTrust,
		AlreadyTrusted,
		TrustNotFound,
		SnapshotOutOfOrder,
		Overflow,
		UnknownSnapshot,
		ContentMismatch,
		TotalsMismatch,
		AlreadyPublished,
		/// Only the attester that registered the decision can write to it.
		NotRegistrar,
		/// More votes than the eligible voters declared for the decision.
		TooManyVotes,
		/// The voter cap can only go up.
		CapLowered,
		/// A final snapshot before the decision's end time.
		VotingNotEnded,
		/// Totals are not canonical JSON `{"option":votes,...}`.
		BadTotals,
		/// The totals do not add up to the votes recorded on chain.
		TotalsNotVoteCount,
		/// Only for decisions or snapshots from before runtime 204.
		NotLegacy,
		/// More voters than the app's published electorate.
		AboveElectorate,
		/// The end of voting must leave at least `MinVotingPeriod`.
		VotingTooShort,
		/// The decision has no rules yet (registered before 204): set them first.
		NoRules,
		/// Rules are already set.
		RulesExist,
		/// Voting ended (grace period included), or the cap cannot change after the end.
		VotingEnded,
		/// Votes are revealed once the decision is closed.
		NotClosed,
		UnknownVote,
		AlreadyRevealed,
		/// The option and salt do not match the commitment recorded for this vote.
		RevealMismatch,
		TooManyReveals,
		/// A position needs a registered domain; a domain has none.
		BadDomain,
		BadCountry,
		CountryRequired,
		CountryOnDomain,
		/// Another category already uses this key (and country, for a position).
		DuplicateCategory,
		/// `seed_catalog_batch` needs a strictly positive limit.
		BadCatalogBatch,
		/// A category in use (trusts recorded) cannot change kind.
		CategoryInUse,
		/// Trust is given in categories of the registry only.
		UnknownCategory,
		/// This block already holds the trust quota (per attester, or of the normal-class weight).
		QuotaExceeded,
		/// This edge (truster, trusted, category) already changed during `TrustChangePeriod`.
		TooSoon,
		/// Classic (sr25519-only) proof refused while hybrid proofs are mandatory.
		HybridRequired,
		/// Ticket attester is not a certified identity attester.
		NotTicketIssuer,
		BadTicketSignature,
		BadTicketLevel,
		/// Certified actions require an adult attestation.
		NotAdult,
		BadNullifier,
		/// This person already used a certified action in this scope.
		NullifierUsed,
		BadTicketCountry,
		BadTicketExpiry,
		BadTicketNonce,
		/// Classic ticket refused because the issuer must present ML-DSA-65.
		TicketPqRequired,
		/// The end date can change only while the decision has no vote.
		EndDateLocked,
		BadGatewayId,
		UnknownGateway,
		RequirementNotMet,
		BadKycLevel,
		/// Requirements lock at the first vote, like the end date.
		RequirementsLocked,
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		#[pallet::call_index(0)]
		#[pallet::weight(T::WeightInfo::add_attester())]
		pub fn add_attester(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(!Attesters::<T>::contains_key(&who), Error::<T>::AttesterExists);
			Attesters::<T>::insert(&who, ());
			Self::deposit_event(Event::AttesterAdded { who });
			Ok(())
		}

		/// Removes an attester and withdraws what it vouched for (`OnAttesterRemoved`).
		#[pallet::call_index(1)]
		#[pallet::weight(T::WeightInfo::remove_attester())]
		pub fn remove_attester(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(Attesters::<T>::contains_key(&who), Error::<T>::UnknownAttester);
			Attesters::<T>::remove(&who);
			T::OnAttesterRemoved::attester_removed(&who);
			Self::deposit_event(Event::AttesterRemoved { who });
			Ok(())
		}

		/// Registers a decision with its clear content (canonical JSON of the question and
		/// options, hashed on chain), the time voting ends (at least `MinVotingPeriod` from now)
		/// and the number of eligible voters (at most the app's published electorate).
		#[pallet::call_index(2)]
		#[pallet::weight(T::WeightInfo::register_decision(content.len() as u32))]
		pub fn register_decision(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			content: BoundedVec<u8, MaxContentLen>,
			category: u32,
			ends_at: u64,
			max_voters: u32,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			ensure!(!Decisions::<T>::contains_key(decision_id), Error::<T>::DecisionExists);
			Self::check_rules(&attester, ends_at, max_voters)?;
			let ends_at = Some(ends_at);
			let content_hash = blake2_256(&content);
			Decisions::<T>::insert(
				decision_id,
				DecisionInfo {
					content_hash,
					category,
					registered_by: attester,
					registered_at: frame_system::Pallet::<T>::block_number(),
					closed: false,
				},
			);
			DecisionRulesOf::<T>::insert(
				decision_id,
				DecisionRules {
					ends_at,
					max_voters,
					min_kyc_level: None,
					require_three_v: false,
				},
			);
			VoteLog::<T>::insert(decision_id, [0u8; 32]);
			DecisionContent::<T>::insert(decision_id, content);
			Self::deposit_event(Event::DecisionRegistered { decision_id, content_hash, category });
			Self::deposit_event(Event::DecisionRulesSet { decision_id, ends_at, max_voters });
			Self::deposit_event(Event::ContentPublished { decision_id });
			Ok(())
		}

		#[pallet::call_index(3)]
		#[pallet::weight((T::WeightInfo::record_vote(), frame_support::dispatch::DispatchClass::Operational))]
		pub fn record_vote(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			voter: T::AccountId,
			commitment: Hash32,
			kind: VoteKind,
			voter_signature: UserProof<T::Signature>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(!Votes::<T>::contains_key(decision_id, &voter), Error::<T>::AlreadyVoted);

			let count = VoteCount::<T>::get(decision_id).checked_add(1).ok_or(Error::<T>::Overflow)?;
			let rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			ensure!(count <= rules.max_voters, Error::<T>::TooManyVotes);
			if let Some(ends_at) = rules.ends_at {
				ensure!(Self::now() <= ends_at.saturating_add(T::VoteGrace::get()), Error::<T>::VotingEnded);
			}

			Self::verify_vote_proof(&decision_id, &voter, &commitment, kind, &voter_signature)?;
			Self::ensure_vote_requirements(&rules, None, true, &attester)?;

			if let Some(log) = VoteLog::<T>::get(decision_id) {
				VoteLog::<T>::insert(decision_id, Self::next_vote_log(&log, &voter, &commitment, kind));
			}
			Votes::<T>::insert(
				decision_id,
				&voter,
				VoteRecord { commitment, kind, recorded_at: frame_system::Pallet::<T>::block_number() },
			);
			VoteCount::<T>::insert(decision_id, count);
			Self::deposit_event(Event::VoteRecorded { decision_id, voter, commitment, kind });
			Ok(())
		}

		#[pallet::call_index(4)]
		#[pallet::weight(T::WeightInfo::record_trust())]
		pub fn record_trust(
			origin: OriginFor<T>,
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			truster_signature: UserProof<T::Signature>,
		) -> DispatchResult {
			let app = Self::ensure_attester(origin)?;
			ensure!(truster != trusted, Error::<T>::SelfTrust);
			ensure!(TrustNonces::<T>::get(&truster) == nonce, Error::<T>::BadTrustNonce);

			Self::verify_trust_proof(&truster, &trusted, category, action, nonce, &truster_signature)?;

			let key = (truster.clone(), trusted.clone(), category);
			match action {
				TrustAction::Give => {
					ensure!(Categories::<T>::contains_key(category), Error::<T>::UnknownCategory);
					ensure!(!TrustEdges::<T>::contains_key(&key), Error::<T>::AlreadyTrusted);
					Self::note_trust_change(&app, &key, Self::trust_call_weight())?;
					TrustEdges::<T>::insert(&key, frame_system::Pallet::<T>::block_number());
					Self::count_trust(&key, Some(&app));
					UncertifiedCategoryUse::<T>::mutate(category, |n| *n = n.saturating_add(1));
					let categories = TrustPairs::<T>::get(&trusted, &truster);
					TrustPairs::<T>::insert(&trusted, &truster, categories.saturating_add(1));
					if categories == 0 {
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_add(1));
						T::OnTrustChanged::pair_added(&truster, &trusted);
					}
				},
				TrustAction::Revoke => {
					ensure!(TrustEdges::<T>::contains_key(&key), Error::<T>::TrustNotFound);
					Self::note_trust_change(&app, &key, Self::trust_call_weight())?;
					TrustEdges::<T>::remove(&key);
					Self::count_trust(&key, None);
					Self::drop_certified_or_uncertified_trust(&key);
					let categories = TrustPairs::<T>::get(&trusted, &truster).saturating_sub(1);
					if categories == 0 {
						TrustPairs::<T>::remove(&trusted, &truster);
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_sub(1));
						T::OnTrustChanged::pair_removed(&truster, &trusted);
					} else {
						TrustPairs::<T>::insert(&trusted, &truster, categories);
					}
				},
			}
			let next = nonce.checked_add(1).ok_or(Error::<T>::Overflow)?;
			TrustNonces::<T>::insert(&truster, next);
			Self::deposit_event(Event::TrustRecorded { truster, trusted, category, action, nonce });
			Ok(())
		}

		/// Publishes a result snapshot with its clear totals. The totals must add up to the
		/// votes recorded on chain; the chain stores their hash, the vote count and the vote
		/// log beside the Merkle root (`MERKLE_VERSION`). The final snapshot closes the decision
		/// and is refused before the decision's end time.
		#[pallet::call_index(5)]
		#[pallet::weight((
			T::WeightInfo::publish_snapshot(totals.len() as u32),
			frame_support::dispatch::DispatchClass::Operational,
		))]
		pub fn publish_snapshot(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			seq: u32,
			merkle_root: Hash32,
			totals: BoundedVec<u8, MaxTotalsLen>,
			is_final: bool,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let mut decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);

			let expected = match LatestSnapshot::<T>::get(decision_id) {
				Some(last) => last.checked_add(1).ok_or(Error::<T>::Overflow)?,
				None => 0,
			};
			ensure!(seq == expected, Error::<T>::SnapshotOutOfOrder);

			if is_final {
				let rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
				if let Some(ends_at) = rules.ends_at {
					ensure!(Self::now() >= ends_at, Error::<T>::VotingNotEnded);
				}
			}

			let vote_count = VoteCount::<T>::get(decision_id);
			let sum = parse_totals(&totals).ok_or(Error::<T>::BadTotals)?;
			ensure!(sum == vote_count as u64, Error::<T>::TotalsNotVoteCount);

			let totals_hash = blake2_256(&totals);
			let vote_log = VoteLog::<T>::get(decision_id);
			Snapshots::<T>::insert(
				decision_id,
				seq,
				SnapshotInfo {
					merkle_root,
					totals_hash,
					is_final,
					published_at: frame_system::Pallet::<T>::block_number(),
				},
			);
			SnapshotProofs::<T>::insert(
				decision_id,
				seq,
				SnapshotProof { vote_count, vote_log, merkle_version: MERKLE_VERSION },
			);
			SnapshotTotals::<T>::insert(decision_id, seq, totals);
			LatestSnapshot::<T>::insert(decision_id, seq);
			if is_final {
				decision.closed = true;
				Decisions::<T>::insert(decision_id, decision);
				FinalSnapshot::<T>::insert(decision_id, seq);
			}
			Self::deposit_event(Event::SnapshotPublished {
				decision_id,
				seq,
				merkle_root,
				totals_hash,
				is_final,
			});
			Self::deposit_event(Event::SnapshotChecked {
				decision_id,
				seq,
				vote_count,
				vote_log,
				merkle_version: MERKLE_VERSION,
			});
			Self::deposit_event(Event::TotalsPublished { decision_id, seq });
			Ok(())
		}

		/// Publishes the clear content of a decision registered before runtime 204. Rejected
		/// unless its blake2-256 equals the decision's `content_hash`.
		#[pallet::call_index(6)]
		#[pallet::weight(T::WeightInfo::publish_content(content.len() as u32))]
		pub fn publish_content(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			content: BoundedVec<u8, MaxContentLen>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!DecisionContent::<T>::contains_key(decision_id), Error::<T>::AlreadyPublished);
			ensure!(blake2_256(&content) == decision.content_hash, Error::<T>::ContentMismatch);
			DecisionContent::<T>::insert(decision_id, content);
			Self::deposit_event(Event::ContentPublished { decision_id });
			Ok(())
		}

		/// Publishes the clear totals of a snapshot published before runtime 204. Rejected
		/// unless their blake2-256 equals the snapshot's `totals_hash`.
		#[pallet::call_index(7)]
		#[pallet::weight(T::WeightInfo::publish_totals(totals.len() as u32))]
		pub fn publish_totals(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			seq: u32,
			totals: BoundedVec<u8, MaxTotalsLen>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			let snapshot = Snapshots::<T>::get(decision_id, seq).ok_or(Error::<T>::UnknownSnapshot)?;
			ensure!(!SnapshotTotals::<T>::contains_key(decision_id, seq), Error::<T>::AlreadyPublished);
			ensure!(blake2_256(&totals) == snapshot.totals_hash, Error::<T>::TotalsMismatch);
			SnapshotTotals::<T>::insert(decision_id, seq, totals);
			Self::deposit_event(Event::TotalsPublished { decision_id, seq });
			Ok(())
		}

		/// Raises the declared number of eligible voters of an open decision (registrar only).
		/// Public: every change is an event.
		#[pallet::call_index(8)]
		#[pallet::weight(T::WeightInfo::raise_max_voters())]
		pub fn raise_max_voters(origin: OriginFor<T>, decision_id: DecisionId, max_voters: u32) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			let mut rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			ensure!(max_voters >= rules.max_voters, Error::<T>::CapLowered);
			ensure!(max_voters <= Electorate::<T>::get(&attester), Error::<T>::AboveElectorate);
			if let Some(ends_at) = rules.ends_at {
				ensure!(Self::now() < ends_at, Error::<T>::VotingEnded);
			}
			rules.max_voters = max_voters;
			let ends_at = rules.ends_at;
			DecisionRulesOf::<T>::insert(decision_id, rules);
			Self::deposit_event(Event::DecisionRulesSet { decision_id, ends_at, max_voters });
			Ok(())
		}

		/// Publishes the electorate of an app (identity attester only).
		#[pallet::call_index(9)]
		#[pallet::weight(T::WeightInfo::set_electorate())]
		pub fn set_electorate(origin: OriginFor<T>, app: T::AccountId, voters: u32) -> DispatchResult {
			T::ElectorateOrigin::ensure_origin(origin)?;
			Electorate::<T>::insert(&app, voters);
			Self::deposit_event(Event::ElectorateSet { app, voters });
			Ok(())
		}

		/// Gives a decision registered before runtime 204 its end time and voter cap, under the
		/// same constraints as a new decision. Until then it takes no vote and cannot close.
		#[pallet::call_index(10)]
		#[pallet::weight(T::WeightInfo::set_rules())]
		pub fn set_rules(origin: OriginFor<T>, decision_id: DecisionId, ends_at: u64, max_voters: u32) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(!DecisionRulesOf::<T>::contains_key(decision_id), Error::<T>::RulesExist);
			Self::check_rules(&attester, ends_at, max_voters)?;
			ensure!(VoteCount::<T>::get(decision_id) <= max_voters, Error::<T>::TooManyVotes);
			DecisionRulesOf::<T>::insert(
				decision_id,
				DecisionRules {
					ends_at: Some(ends_at),
					max_voters,
					min_kyc_level: None,
					require_three_v: false,
				},
			);
			Self::deposit_event(Event::DecisionRulesSet { decision_id, ends_at: Some(ends_at), max_voters });
			Ok(())
		}

		/// Opens votes of a closed decision: each option and salt must match the commitment
		/// recorded at voting time. When every vote is revealed, the chain compares its own count
		/// with the final totals (`RecountOf`).
		#[pallet::call_index(11)]
		#[pallet::weight((
			T::WeightInfo::reveal_votes(reveals.len() as u32),
			frame_support::dispatch::DispatchClass::Operational,
		))]
		pub fn reveal_votes(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			reveals: alloc::vec::Vec<Reveal<T::AccountId>>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			ensure!(reveals.len() as u32 <= T::MaxRevealsPerCall::get(), Error::<T>::TooManyReveals);
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(decision.closed, Error::<T>::NotClosed);
			for r in &reveals {
				let vote = Votes::<T>::get(decision_id, &r.voter).ok_or(Error::<T>::UnknownVote)?;
				ensure!(!Revealed::<T>::contains_key(decision_id, &r.voter), Error::<T>::AlreadyRevealed);
				ensure!(commitment_of(&decision_id, &r.option, &r.salt) == vote.commitment, Error::<T>::RevealMismatch);
				Revealed::<T>::insert(decision_id, &r.voter, ());
				RevealedTally::<T>::mutate(decision_id, &r.option, |n| *n = n.saturating_add(1));
			}
			let revealed = RevealedCount::<T>::get(decision_id).saturating_add(reveals.len() as u32);
			RevealedCount::<T>::insert(decision_id, revealed);
			Self::deposit_event(Event::VotesRevealed { decision_id, count: reveals.len() as u32 });
			let votes = VoteCount::<T>::get(decision_id);
			if revealed == votes {
				let matches = FinalSnapshot::<T>::get(decision_id)
					.and_then(|seq| SnapshotTotals::<T>::get(decision_id, seq))
					.and_then(|t| {
						parse_tally(&t).map(|pairs| {
							pairs.iter().all(|(option, n)| {
								BoundedVec::<u8, MaxOptionLen>::try_from(option.to_vec())
									.map(|o| RevealedTally::<T>::get(decision_id, &o) as u64 == *n)
									.unwrap_or(false)
							}) && pairs.iter().map(|(_, n)| *n).sum::<u64>() == votes as u64
						})
					})
					.unwrap_or(false);
				RecountOf::<T>::insert(decision_id, Recount { matches, votes });
				Self::deposit_event(Event::ResultRecounted { decision_id, votes, matches });
			}
			Ok(())
		}

		/// Adds or updates a category of the common list (admin origin). A position names its
		/// domain. A category with trusts recorded keeps its kind, so that its counts stay right.
		#[pallet::call_index(12)]
		#[pallet::weight(Weight::from_parts(20_000_000, 1_000).saturating_add(T::DbWeight::get().reads_writes(5, 3)))]
		pub fn set_category(
			origin: OriginFor<T>,
			id: u32,
			kind: CategoryKind,
			domain: Option<u32>,
			key: BoundedVec<u8, MaxCategoryKeyLen>,
			country: Option<Country>,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			match (kind, domain, country) {
				(CategoryKind::Domain, None, None) => {},
				(CategoryKind::Domain, None, Some(_)) => {
					return Err(Error::<T>::CountryOnDomain.into())
				},
				(CategoryKind::Position, Some(d), Some(c)) => {
					ensure!(
						Categories::<T>::get(d).is_some_and(|c| c.kind == CategoryKind::Domain),
						Error::<T>::BadDomain
					);
					ensure!(Self::is_country(&c), Error::<T>::BadCountry);
				},
				(CategoryKind::Position, Some(_), None) => {
					return Err(Error::<T>::CountryRequired.into())
				},
				_ => return Err(Error::<T>::BadDomain.into()),
			}
			let was = Categories::<T>::get(id).map_or(CategoryKind::Domain, |c| c.kind);
			ensure!(was == kind || CategoryUse::<T>::get(id) == 0, Error::<T>::CategoryInUse);
			ensure!(
				!Self::category_taken(id, kind, &key, country),
				Error::<T>::DuplicateCategory
			);
			if let Some(old) = Categories::<T>::get(id) {
				Self::drop_category_index(&old);
			}
			let info = CategoryInfo { kind, domain, key, country };
			Categories::<T>::insert(id, info.clone());
			Self::put_category_index(id, &info);
			Self::deposit_event(Event::CategorySet { id, kind, domain, country });
			Ok(())
		}

		/// When `required` is true, classic (sr25519-only) vote/trust proofs are refused.
		/// Default is false. Root only.
		#[pallet::call_index(13)]
		#[pallet::weight(T::WeightInfo::set_hybrid_required())]
		pub fn set_hybrid_required(origin: OriginFor<T>, required: bool) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			HybridRequired::<T>::put(required);
			Self::deposit_event(Event::HybridRequiredSet { required });
			Ok(())
		}

		/// Inserts up to `limit` missing catalog positions. An id or a (key, country) already
		/// present is skipped. Root only. Used after the upgrade, in several blocks.
		#[pallet::call_index(14)]
		#[pallet::weight(Weight::from_parts(20_000_000, 1_000).saturating_add(
			T::DbWeight::get().reads_writes((*limit as u64).saturating_mul(3).saturating_add(1), (*limit as u64).saturating_mul(2).saturating_add(1))
		))]
		pub fn seed_catalog_batch(origin: OriginFor<T>, limit: u32) -> DispatchResultWithPostInfo {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(limit > 0, Error::<T>::BadCatalogBatch);
			let mut added = 0u32;
			let mut inspected = 0u32;
			let mut reads = 1u64;
			let mut writes = 1u64;
			let start = CatalogSeedCursor::<T>::get() as usize;
			for (id, key, domain, country) in CATALOG_POSITIONS.iter().skip(start) {
				if inspected >= limit {
					break;
				}
				inspected = inspected.saturating_add(1);
				reads += 1;
				if Categories::<T>::contains_key(*id) {
					continue;
				}
				let key = BoundedVec::truncate_from(key.to_vec());
				reads += 1;
				if Self::category_taken(*id, CategoryKind::Position, &key, Some(*country)) {
					continue;
				}
				let info = CategoryInfo {
					kind: CategoryKind::Position,
					domain: Some(*domain),
					key,
					country: Some(*country),
				};
				Categories::<T>::insert(*id, info.clone());
				Self::put_category_index(*id, &info);
				writes += 2;
				added += 1;
			}
			CatalogSeedCursor::<T>::put((start as u32).saturating_add(inspected));
			Self::deposit_event(Event::CatalogBatchSeeded { added });
			Ok(Some(
				Weight::from_parts(20_000_000, 1_000)
					.saturating_add(T::DbWeight::get().reads_writes(reads, writes)),
			)
			.into())
		}

		/// Records a certified ZOOZ vote. The ticket is signed by the gateway or an approved
		/// identity attester. The vote counts only in the certified count.
		#[pallet::call_index(15)]
		#[pallet::weight((T::WeightInfo::record_certified_vote(), frame_support::dispatch::DispatchClass::Operational))]
		pub fn record_certified_vote(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			voter: T::AccountId,
			commitment: Hash32,
			kind: VoteKind,
			voter_signature: UserProof<T::Signature>,
			ticket: CertifiedVoteTicket<T::AccountId, T::Signature>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(!Votes::<T>::contains_key(decision_id, &voter), Error::<T>::AlreadyVoted);

			let count = VoteCount::<T>::get(decision_id).checked_add(1).ok_or(Error::<T>::Overflow)?;
			let rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			ensure!(count <= rules.max_voters, Error::<T>::TooManyVotes);
			if let Some(ends_at) = rules.ends_at {
				ensure!(Self::now() <= ends_at.saturating_add(T::VoteGrace::get()), Error::<T>::VotingEnded);
			}

			Self::verify_vote_proof(&decision_id, &voter, &commitment, kind, &voter_signature)?;
			Self::finish_certified_vote(
				attester,
				decision_id,
				voter,
				commitment,
				kind,
				ticket,
				true,
				count,
				&rules,
				decision.category,
			)
		}

		/// Records a certified ZOOZ trust. Give needs a ticket. Revoke uses the stored edge.
		#[pallet::call_index(16)]
		#[pallet::weight(T::WeightInfo::record_certified_trust())]
		#[allow(clippy::too_many_arguments)]
		pub fn record_certified_trust(
			origin: OriginFor<T>,
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			truster_signature: UserProof<T::Signature>,
			ticket: Option<CertifiedTrustTicket<T::AccountId, T::Signature>>,
		) -> DispatchResult {
			let app = Self::ensure_attester(origin)?;
			ensure!(truster != trusted, Error::<T>::SelfTrust);
			ensure!(TrustNonces::<T>::get(&truster) == nonce, Error::<T>::BadTrustNonce);
			Self::verify_trust_proof(&truster, &trusted, category, action, nonce, &truster_signature)?;
			Self::finish_certified_trust(app, truster, trusted, category, action, nonce, ticket, true)
		}

		/// Vote sent by the app. The person signature is absent, so the third V is grey.
		#[pallet::call_index(18)]
		#[pallet::weight((T::WeightInfo::record_vote_by_app(), frame_support::dispatch::DispatchClass::Operational))]
		pub fn record_vote_by_app(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			voter: T::AccountId,
			commitment: Hash32,
			kind: VoteKind,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(!Votes::<T>::contains_key(decision_id, &voter), Error::<T>::AlreadyVoted);
			let count = VoteCount::<T>::get(decision_id).checked_add(1).ok_or(Error::<T>::Overflow)?;
			let rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			ensure!(count <= rules.max_voters, Error::<T>::TooManyVotes);
			if let Some(ends_at) = rules.ends_at {
				ensure!(Self::now() <= ends_at.saturating_add(T::VoteGrace::get()), Error::<T>::VotingEnded);
			}
			Self::ensure_vote_requirements(&rules, None, false, &attester)?;
			if let Some(log) = VoteLog::<T>::get(decision_id) {
				VoteLog::<T>::insert(decision_id, Self::next_vote_log(&log, &voter, &commitment, kind));
			}
			Votes::<T>::insert(
				decision_id,
				&voter,
				VoteRecord { commitment, kind, recorded_at: frame_system::Pallet::<T>::block_number() },
			);
			VoteCount::<T>::insert(decision_id, count);
			Self::deposit_event(Event::VoteRecorded { decision_id, voter, commitment, kind });
			Ok(())
		}

		/// Certified vote sent by the app without the person's signature.
		#[pallet::call_index(19)]
		#[pallet::weight((T::WeightInfo::record_certified_vote_by_app(), frame_support::dispatch::DispatchClass::Operational))]
		pub fn record_certified_vote_by_app(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			voter: T::AccountId,
			commitment: Hash32,
			kind: VoteKind,
			ticket: CertifiedVoteTicket<T::AccountId, T::Signature>,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(!Votes::<T>::contains_key(decision_id, &voter), Error::<T>::AlreadyVoted);
			let count = VoteCount::<T>::get(decision_id).checked_add(1).ok_or(Error::<T>::Overflow)?;
			let rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			ensure!(count <= rules.max_voters, Error::<T>::TooManyVotes);
			if let Some(ends_at) = rules.ends_at {
				ensure!(Self::now() <= ends_at.saturating_add(T::VoteGrace::get()), Error::<T>::VotingEnded);
			}
			Self::finish_certified_vote(
				attester,
				decision_id,
				voter,
				commitment,
				kind,
				ticket,
				false,
				count,
				&rules,
				decision.category,
			)
		}

		/// Trust sent by the app without the person's signature.
		#[pallet::call_index(20)]
		#[pallet::weight(T::WeightInfo::record_trust_by_app())]
		#[allow(clippy::too_many_arguments)]
		pub fn record_trust_by_app(
			origin: OriginFor<T>,
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
		) -> DispatchResult {
			let app = Self::ensure_attester(origin)?;
			ensure!(truster != trusted, Error::<T>::SelfTrust);
			ensure!(TrustNonces::<T>::get(&truster) == nonce, Error::<T>::BadTrustNonce);
			let key = (truster.clone(), trusted.clone(), category);
			match action {
				TrustAction::Give => {
					ensure!(Categories::<T>::contains_key(category), Error::<T>::UnknownCategory);
					ensure!(!TrustEdges::<T>::contains_key(&key), Error::<T>::AlreadyTrusted);
					Self::note_trust_change(&app, &key, Self::trust_call_weight())?;
					TrustEdges::<T>::insert(&key, frame_system::Pallet::<T>::block_number());
					Self::count_trust(&key, Some(&app));
					UncertifiedCategoryUse::<T>::mutate(category, |n| *n = n.saturating_add(1));
					let categories = TrustPairs::<T>::get(&trusted, &truster);
					TrustPairs::<T>::insert(&trusted, &truster, categories.saturating_add(1));
					if categories == 0 {
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_add(1));
						T::OnTrustChanged::pair_added(&truster, &trusted);
					}
				},
				TrustAction::Revoke => {
					ensure!(TrustEdges::<T>::contains_key(&key), Error::<T>::TrustNotFound);
					Self::note_trust_change(&app, &key, Self::trust_call_weight())?;
					TrustEdges::<T>::remove(&key);
					Self::count_trust(&key, None);
					Self::drop_certified_or_uncertified_trust(&key);
					let categories = TrustPairs::<T>::get(&trusted, &truster).saturating_sub(1);
					if categories == 0 {
						TrustPairs::<T>::remove(&trusted, &truster);
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_sub(1));
						T::OnTrustChanged::pair_removed(&truster, &trusted);
					} else {
						TrustPairs::<T>::insert(&trusted, &truster, categories);
					}
				},
			}
			let next = nonce.checked_add(1).ok_or(Error::<T>::Overflow)?;
			TrustNonces::<T>::insert(&truster, next);
			Self::deposit_event(Event::TrustRecorded { truster, trusted, category, action, nonce });
			Ok(())
		}

		/// Certified trust sent by the app without the person's signature.
		#[pallet::call_index(21)]
		#[pallet::weight(T::WeightInfo::record_certified_trust_by_app())]
		#[allow(clippy::too_many_arguments)]
		pub fn record_certified_trust_by_app(
			origin: OriginFor<T>,
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			ticket: Option<CertifiedTrustTicket<T::AccountId, T::Signature>>,
		) -> DispatchResult {
			let app = Self::ensure_attester(origin)?;
			ensure!(truster != trusted, Error::<T>::SelfTrust);
			ensure!(TrustNonces::<T>::get(&truster) == nonce, Error::<T>::BadTrustNonce);
			Self::finish_certified_trust(app, truster, trusted, category, action, nonce, ticket, false)
		}

		/// Creator sets the vote requirement. Locked at the first vote.
		#[pallet::call_index(22)]
		#[pallet::weight(T::WeightInfo::set_decision_requirements())]
		pub fn set_decision_requirements(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			min_kyc_level: Option<u8>,
			require_three_v: bool,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(VoteCount::<T>::get(decision_id) == 0, Error::<T>::RequirementsLocked);
			if let Some(level) = min_kyc_level {
				ensure!((1..=3).contains(&level), Error::<T>::BadKycLevel);
			}
			let mut rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			rules.min_kyc_level = min_kyc_level;
			rules.require_three_v = require_three_v;
			DecisionRulesOf::<T>::insert(decision_id, rules);
			Self::deposit_event(Event::DecisionRequirementsSet {
				decision_id,
				min_kyc_level,
				require_three_v,
			});
			Ok(())
		}

		/// Changes the end date of an open decision that has no vote yet. Locked from the first vote.
		#[pallet::call_index(17)]
		#[pallet::weight(T::WeightInfo::change_ends_at())]
		pub fn change_ends_at(
			origin: OriginFor<T>,
			decision_id: DecisionId,
			ends_at: u64,
		) -> DispatchResult {
			let attester = Self::ensure_attester(origin)?;
			let decision = Decisions::<T>::get(decision_id).ok_or(Error::<T>::UnknownDecision)?;
			ensure!(decision.registered_by == attester, Error::<T>::NotRegistrar);
			ensure!(!decision.closed, Error::<T>::DecisionClosed);
			ensure!(VoteCount::<T>::get(decision_id) == 0, Error::<T>::EndDateLocked);
			let mut rules = DecisionRulesOf::<T>::get(decision_id).ok_or(Error::<T>::NoRules)?;
			Self::check_rules(&attester, ends_at, rules.max_voters)?;
			rules.ends_at = Some(ends_at);
			let max_voters = rules.max_voters;
			DecisionRulesOf::<T>::insert(decision_id, rules);
			Self::deposit_event(Event::DecisionRulesSet {
				decision_id,
				ends_at: Some(ends_at),
				max_voters,
			});
			Ok(())
		}
	}

	impl<T: Config> Pallet<T> {
		pub(crate) fn now() -> u64 {
			T::Time::now().as_millis().min(u64::MAX as u128) as u64
		}

		fn verify_vote_proof(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			commitment: &Hash32,
			kind: VoteKind,
			proof: &UserProof<T::Signature>,
		) -> DispatchResult {
			match proof {
				UserProof::Classic(sig) => {
					ensure!(!HybridRequired::<T>::get(), Error::<T>::HybridRequired);
					let payload = Self::vote_payload(decision_id, voter, commitment, kind);
					ensure!(sig.verify(&payload[..], voter), Error::<T>::BadVoterSignature);
				},
				UserProof::Hybrid { classic, mldsa_pk, mldsa_sig } => {
					let pk = Self::mldsa_pk_array(mldsa_pk).ok_or(Error::<T>::BadVoterSignature)?;
					let sig = Self::mldsa_sig_array(mldsa_sig).ok_or(Error::<T>::BadVoterSignature)?;
					let payload = Self::vote_payload_v2(decision_id, voter, commitment, kind, &pk);
					ensure!(classic.verify(&payload[..], voter), Error::<T>::BadVoterSignature);
					ensure!(verify_ml_dsa_65(&pk, &sig, &payload), Error::<T>::BadVoterSignature);
				},
			}
			Ok(())
		}

		fn verify_trust_proof(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			proof: &UserProof<T::Signature>,
		) -> DispatchResult {
			match proof {
				UserProof::Classic(sig) => {
					ensure!(!HybridRequired::<T>::get(), Error::<T>::HybridRequired);
					let payload = Self::trust_payload(truster, trusted, category, action, nonce);
					ensure!(sig.verify(&payload[..], truster), Error::<T>::BadTrusterSignature);
				},
				UserProof::Hybrid { classic, mldsa_pk, mldsa_sig } => {
					let pk = Self::mldsa_pk_array(mldsa_pk).ok_or(Error::<T>::BadTrusterSignature)?;
					let sig = Self::mldsa_sig_array(mldsa_sig).ok_or(Error::<T>::BadTrusterSignature)?;
					let payload =
						Self::trust_payload_v2(truster, trusted, category, action, nonce, &pk);
					ensure!(classic.verify(&payload[..], truster), Error::<T>::BadTrusterSignature);
					ensure!(verify_ml_dsa_65(&pk, &sig, &payload), Error::<T>::BadTrusterSignature);
				},
			}
			Ok(())
		}

		fn mldsa_pk_array(pk: &MlDsa65Public) -> Option<[u8; ML_DSA_65_PK_LEN]> {
			pk.as_slice().try_into().ok()
		}

		fn mldsa_sig_array(sig: &MlDsa65Signature) -> Option<[u8; ML_DSA_65_SIG_LEN]> {
			sig.as_slice().try_into().ok()
		}

		/// Refuses when this attester, or the block, is over the trust quota, or when this edge
		/// already changed during `TrustChangePeriod`. Counts the call when it passes.
		fn note_trust_change(
			app: &T::AccountId,
			edge: &(T::AccountId, T::AccountId, u32),
			added_weight: frame_support::weights::Weight,
		) -> DispatchResult {
			let now = Self::now();
			if let Some(at) = TrustChangedAt::<T>::get((edge.0.clone(), edge.1.clone(), edge.2)) {
				ensure!(now.saturating_sub(at) >= T::TrustChangePeriod::get(), Error::<T>::TooSoon);
			}
			let block = frame_system::Pallet::<T>::block_number();
			let (seen, n) = TrustsByAttesterInBlock::<T>::get(app);
			let n = if seen == block { n } else { 0 };
			ensure!(n < T::MaxTrustsPerBlock::get(), Error::<T>::QuotaExceeded);

			let weights = <T as frame_system::Config>::BlockWeights::get();
			let normal = weights.get(frame_support::dispatch::DispatchClass::Normal);
			let cap = (T::TrustBlockQuota::get() * normal.max_total.unwrap_or_default()).ref_time();
			let added = added_weight.ref_time();
			let (wblock, used) = TrustWeightInBlock::<T>::get();
			let used = if wblock == block { used } else { 0 };
			let next = used.saturating_add(added);
			ensure!(next <= cap, Error::<T>::QuotaExceeded);

			TrustChangedAt::<T>::insert((edge.0.clone(), edge.1.clone(), edge.2), now);
			TrustsByAttesterInBlock::<T>::insert(app, (block, n.saturating_add(1)));
			TrustWeightInBlock::<T>::put((block, next));
			Ok(())
		}

		/// Weight charged for `record_trust` (includes quota / change-period storage).
		fn trust_call_weight() -> frame_support::weights::Weight {
			T::WeightInfo::record_trust()
		}

		/// Weight charged for `record_certified_trust`.
		fn certified_trust_call_weight() -> frame_support::weights::Weight {
			T::WeightInfo::record_certified_trust()
		}

		fn check_rules(attester: &T::AccountId, ends_at: u64, max_voters: u32) -> DispatchResult {
			ensure!(ends_at >= Self::now().saturating_add(T::MinVotingPeriod::get()), Error::<T>::VotingTooShort);
			ensure!(max_voters <= Electorate::<T>::get(attester), Error::<T>::AboveElectorate);
			Ok(())
		}

		fn ensure_attester(origin: OriginFor<T>) -> Result<T::AccountId, DispatchError> {
			let who = ensure_signed(origin)?;
			ensure!(Attesters::<T>::contains_key(&who), Error::<T>::NotAttester);
			Ok(who)
		}

		/// Whether trust in `category` is counted per app (a registered position).
		pub fn is_position(category: u32) -> bool {
			Categories::<T>::get(category).is_some_and(|c| c.kind == CategoryKind::Position)
		}

		fn is_country(country: &Country) -> bool {
			country.iter().all(|b| b.is_ascii_uppercase())
		}

		pub(crate) fn category_index_key(
			kind: CategoryKind,
			key: &BoundedVec<u8, MaxCategoryKeyLen>,
			country: Option<Country>,
		) -> (CategoryKind, BoundedVec<u8, MaxCategoryKeyLen>, Option<Country>) {
			(kind, key.clone(), country)
		}

		pub(crate) fn put_category_index(id: u32, info: &CategoryInfo) {
			CategoryByKey::<T>::insert(
				Self::category_index_key(info.kind, &info.key, info.country),
				id,
			);
		}

		pub(crate) fn drop_category_index(info: &CategoryInfo) {
			CategoryByKey::<T>::remove(Self::category_index_key(info.kind, &info.key, info.country));
		}

		/// Rebuild the lookup map from the registry. Used by migrations; runtime lookups
		/// read `CategoryByKey` directly.
		pub(crate) fn rebuild_category_index() -> (u64, u64) {
			let _ = CategoryByKey::<T>::clear(u32::MAX, None);
			let mut reads = 1u64;
			let mut writes = 1u64;
			for (id, info) in Categories::<T>::iter() {
				reads += 1;
				Self::put_category_index(id, &info);
				writes += 1;
			}
			(reads, writes)
		}

		/// A domain key is unique. A position key is unique inside its country, so France can
		/// add its own prime minister next to Israel's.
		pub(crate) fn category_taken(
			id: u32,
			kind: CategoryKind,
			key: &BoundedVec<u8, MaxCategoryKeyLen>,
			country: Option<Country>,
		) -> bool {
			CategoryByKey::<T>::get(Self::category_index_key(kind, key, country))
				.is_some_and(|other_id| other_id != id)
		}

		/// Counts a trust edge given (`app`: the attester recording it) or revoked (`None`) in
		/// the per-category counters. A revoked edge leaves the count it was added to.
		pub(crate) fn count_trust(key: &(T::AccountId, T::AccountId, u32), app: Option<&T::AccountId>) {
			let (truster, trusted, category) = key;
			let category = *category;
			match app {
				Some(app) => {
					CategoryUse::<T>::mutate(category, |n| *n = n.saturating_add(1));
					if Self::is_position(category) {
						TrustEdgeApp::<T>::insert(key, app);
						TrustReceivedFor::<T>::mutate((trusted, app, category), |n| *n = n.saturating_add(1));
					} else {
						TrustReceivedIn::<T>::mutate(trusted, category, |n| *n = n.saturating_add(1));
					}
				},
				None => {
					CategoryUse::<T>::mutate_exists(category, |n| Self::decrement(n));
					match TrustEdgeApp::<T>::take((truster, trusted, category)) {
						Some(app) => TrustReceivedFor::<T>::mutate_exists((trusted, &app, category), |n| Self::decrement(n)),
						None => TrustReceivedIn::<T>::mutate_exists(trusted, category, |n| Self::decrement(n)),
					}
				},
			}
		}

		/// Lowers a counter by one, removing it at zero.
		fn decrement(n: &mut Option<u32>) {
			*n = n.map(|v| v.saturating_sub(1)).filter(|v| *v > 0);
		}

		/// Bytes the voter key signs for classic `record_vote` (v1).
		pub fn vote_payload(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			commitment: &Hash32,
			kind: VoteKind,
		) -> Vec<u8> {
			(VOTE_CONTEXT, T::ChainTag::get(), decision_id, voter, commitment, kind).encode()
		}

		/// Bytes both classic and ML-DSA keys sign for hybrid `record_vote` (v2).
		/// Same vote fields as v1, plus `blake2_256(mldsa_pk)` so the sr25519 key binds the PQ key.
		pub fn vote_payload_v2(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			commitment: &Hash32,
			kind: VoteKind,
			mldsa_pk: &[u8; ML_DSA_65_PK_LEN],
		) -> Vec<u8> {
			(
				VOTE_CONTEXT_V2,
				T::ChainTag::get(),
				decision_id,
				voter,
				commitment,
				kind,
				blake2_256(mldsa_pk),
			)
				.encode()
		}

		/// Bytes the truster key signs for classic `record_trust` (v1).
		pub fn trust_payload(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
		) -> Vec<u8> {
			(TRUST_CONTEXT, T::ChainTag::get(), truster, trusted, category, action, nonce).encode()
		}

		/// Bytes both classic and ML-DSA keys sign for hybrid `record_trust` (v2).
		pub fn trust_payload_v2(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			mldsa_pk: &[u8; ML_DSA_65_PK_LEN],
		) -> Vec<u8> {
			(
				TRUST_CONTEXT_V2,
				T::ChainTag::get(),
				truster,
				trusted,
				category,
				action,
				nonce,
				blake2_256(mldsa_pk),
			)
				.encode()
		}

		pub fn genesis_hash() -> T::Hash {
			frame_system::Pallet::<T>::block_hash(BlockNumberFor::<T>::zero())
		}

		pub fn certified_vote_ticket_payload(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			ticket: &CertifiedVoteTicket<T::AccountId, T::Signature>,
		) -> Vec<u8> {
			(
				CERTIFIED_VOTE_TICKET_CONTEXT,
				T::ChainTag::get(),
				Self::genesis_hash(),
				decision_id,
				voter,
				ticket.nullifier,
				ticket.level,
				ticket.over_18,
				ticket.counts_as_national,
				ticket.gateway_id,
				ticket.nonce,
				ticket.expires_at,
			)
				.encode()
		}

		pub fn certified_vote_ticket_payload_hybrid(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			ticket: &CertifiedVoteTicket<T::AccountId, T::Signature>,
			mldsa_pk: &[u8; ML_DSA_65_PK_LEN],
		) -> Vec<u8> {
			(
				CERTIFIED_VOTE_TICKET_CONTEXT_HYBRID,
				T::ChainTag::get(),
				Self::genesis_hash(),
				decision_id,
				voter,
				ticket.nullifier,
				ticket.level,
				ticket.over_18,
				ticket.counts_as_national,
				ticket.gateway_id,
				ticket.nonce,
				ticket.expires_at,
				blake2_256(mldsa_pk),
			)
				.encode()
		}

		pub fn certified_trust_ticket_payload(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			ticket: &CertifiedTrustTicket<T::AccountId, T::Signature>,
		) -> Vec<u8> {
			(
				CERTIFIED_TRUST_TICKET_CONTEXT,
				T::ChainTag::get(),
				Self::genesis_hash(),
				truster,
				trusted,
				category,
				ticket.nullifier,
				ticket.level,
				ticket.over_18,
				ticket.gateway_id,
				ticket.nonce,
				ticket.expires_at,
			)
				.encode()
		}

		pub fn certified_trust_ticket_payload_hybrid(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			ticket: &CertifiedTrustTicket<T::AccountId, T::Signature>,
			mldsa_pk: &[u8; ML_DSA_65_PK_LEN],
		) -> Vec<u8> {
			(
				CERTIFIED_TRUST_TICKET_CONTEXT_HYBRID,
				T::ChainTag::get(),
				Self::genesis_hash(),
				truster,
				trusted,
				category,
				ticket.nullifier,
				ticket.level,
				ticket.over_18,
				ticket.gateway_id,
				ticket.nonce,
				ticket.expires_at,
				blake2_256(mldsa_pk),
			)
				.encode()
		}

		fn verify_ticket_fields(
			level: u8,
			over_18: bool,
			nullifier: &Hash32,
			attester: &T::AccountId,
			expires_at: u64,
		) -> DispatchResult {
			ensure!((1..=3).contains(&level), Error::<T>::BadTicketLevel);
			ensure!(over_18, Error::<T>::NotAdult);
			ensure!(*nullifier != [0u8; 32], Error::<T>::BadNullifier);
			ensure!(T::IsCertifiedTicketIssuer::contains(attester), Error::<T>::NotTicketIssuer);
			let now = Self::now();
			ensure!(expires_at > now, Error::<T>::BadTicketExpiry);
			ensure!(
				expires_at <= now.saturating_add(T::MaxTicketTtl::get()),
				Error::<T>::BadTicketExpiry
			);
			Ok(())
		}

		fn ticket_needs_hybrid(attester: &T::AccountId) -> bool {
			HybridRequired::<T>::get()
				|| T::CertifiedTicketPq::attester_pq_required()
				|| T::CertifiedTicketPq::registered_mldsa(attester).is_some()
		}

		fn verify_ticket_signature(
			attester: &T::AccountId,
			classic_payload: &[u8],
			hybrid_payload: impl FnOnce(&[u8; ML_DSA_65_PK_LEN]) -> Vec<u8>,
			proof: &UserProof<T::Signature>,
		) -> DispatchResult {
			match proof {
				UserProof::Classic(sig) => {
					ensure!(!Self::ticket_needs_hybrid(attester), Error::<T>::TicketPqRequired);
					ensure!(sig.verify(classic_payload, attester), Error::<T>::BadTicketSignature);
				},
				UserProof::Hybrid { classic, mldsa_pk, mldsa_sig } => {
					let pk = Self::mldsa_pk_array(mldsa_pk).ok_or(Error::<T>::BadTicketSignature)?;
					let sig = Self::mldsa_sig_array(mldsa_sig).ok_or(Error::<T>::BadTicketSignature)?;
					if let Some(registered) = T::CertifiedTicketPq::registered_mldsa(attester) {
						ensure!(registered == pk, Error::<T>::BadTicketSignature);
					} else if Self::ticket_needs_hybrid(attester) {
						return Err(Error::<T>::TicketPqRequired.into());
					}
					let payload = hybrid_payload(&pk);
					ensure!(classic.verify(&payload[..], attester), Error::<T>::BadTicketSignature);
					ensure!(verify_ml_dsa_65(&pk, &sig, &payload), Error::<T>::BadTicketSignature);
				},
			}
			Ok(())
		}

		fn verify_vote_ticket(
			decision_id: &DecisionId,
			voter: &T::AccountId,
			ticket: &CertifiedVoteTicket<T::AccountId, T::Signature>,
		) -> DispatchResult {
			Self::verify_ticket_fields(
				ticket.level,
				ticket.over_18,
				&ticket.nullifier,
				&ticket.attester,
				ticket.expires_at,
			)?;
			Self::verify_ticket_gateway(&ticket.attester, ticket.gateway_id)?;
			ensure!(
				CertifiedVoteTicketNonces::<T>::get(voter) == ticket.nonce,
				Error::<T>::BadTicketNonce
			);
			let classic = Self::certified_vote_ticket_payload(decision_id, voter, ticket);
			Self::verify_ticket_signature(
				&ticket.attester,
				&classic,
				|pk| Self::certified_vote_ticket_payload_hybrid(decision_id, voter, ticket, pk),
				&ticket.signature,
			)
		}

		fn verify_trust_ticket(
			truster: &T::AccountId,
			trusted: &T::AccountId,
			category: u32,
			nonce: u32,
			ticket: &CertifiedTrustTicket<T::AccountId, T::Signature>,
		) -> DispatchResult {
			Self::verify_ticket_fields(
				ticket.level,
				ticket.over_18,
				&ticket.nullifier,
				&ticket.attester,
				ticket.expires_at,
			)?;
			Self::verify_ticket_gateway(&ticket.attester, ticket.gateway_id)?;
			ensure!(ticket.nonce == nonce, Error::<T>::BadTicketNonce);
			let classic = Self::certified_trust_ticket_payload(truster, trusted, category, ticket);
			Self::verify_ticket_signature(
				&ticket.attester,
				&classic,
				|pk| Self::certified_trust_ticket_payload_hybrid(truster, trusted, category, ticket, pk),
				&ticket.signature,
			)
		}

		fn note_certified_vote_bucket(
			decision_id: DecisionId,
			category: u32,
			counts_as_national: bool,
		) {
			let Some(info) = Categories::<T>::get(category) else { return };
			if info.kind != CategoryKind::Position {
				return;
			}
			if counts_as_national {
				CertifiedNationalVoteCount::<T>::mutate(decision_id, |n| *n = n.saturating_add(1));
			} else {
				CertifiedInternationalVoteCount::<T>::mutate(decision_id, |n| *n = n.saturating_add(1));
			}
		}

		fn drop_certified_or_uncertified_trust(key: &(T::AccountId, T::AccountId, u32)) {
			if let Some(record) = CertifiedTrusts::<T>::take(key) {
				TrustNullifiers::<T>::remove(record.nullifier);
				CertifiedCategoryUse::<T>::mutate_exists(key.2, |n| Self::decrement(n));
			} else {
				UncertifiedCategoryUse::<T>::mutate_exists(key.2, |n| Self::decrement(n));
			}
		}

		fn verify_ticket_gateway(attester: &T::AccountId, gateway_id: u32) -> DispatchResult {
			if gateway_id == 0 {
				ensure!(T::ThreeV::gateway_id_of(attester).is_none(), Error::<T>::BadGatewayId);
				return Ok(());
			}
			let (key, _) = T::ThreeV::approved_gateway(gateway_id).ok_or(Error::<T>::UnknownGateway)?;
			ensure!(key == *attester, Error::<T>::BadGatewayId);
			Ok(())
		}

		fn app_version_of(app: &T::AccountId) -> BoundedVec<u8, MaxAppVersionLen> {
			match T::ThreeV::person_sign_version(app) {
				Some(version) => BoundedVec::truncate_from(version),
				None => BoundedVec::default(),
			}
		}

		fn anti_duplicate_green(gateway_id: u32) -> bool {
			matches!(T::ThreeV::approved_gateway(gateway_id), Some((_, kind)) if kind == 1 || kind == 2)
		}

		fn three_v_green(
			level: u8,
			gateway_id: u32,
			person_signed: bool,
			app: &T::AccountId,
			app_version: &BoundedVec<u8, MaxAppVersionLen>,
		) -> bool {
			let kyc = (1..=3).contains(&level);
			let anti = Self::anti_duplicate_green(gateway_id);
			let current = T::ThreeV::person_sign_version(app);
			let person = person_signed
				&& !app_version.is_empty()
				&& current.as_ref().map(|v| v.as_slice()) == Some(app_version.as_slice());
			kyc && anti && person
		}

		fn ensure_vote_requirements(
			rules: &DecisionRules,
			ticket_level: Option<u8>,
			person_signed: bool,
			app: &T::AccountId,
		) -> DispatchResult {
			if let Some(min) = rules.min_kyc_level {
				let level = ticket_level.ok_or(Error::<T>::RequirementNotMet)?;
				ensure!(level >= min, Error::<T>::RequirementNotMet);
			}
			if rules.require_three_v {
				ensure!(false, Error::<T>::RequirementNotMet);
			}
			let _ = (person_signed, app);
			Ok(())
		}

		fn finish_certified_vote(
			attester: T::AccountId,
			decision_id: DecisionId,
			voter: T::AccountId,
			commitment: Hash32,
			kind: VoteKind,
			ticket: CertifiedVoteTicket<T::AccountId, T::Signature>,
			person_signed: bool,
			count: u32,
			rules: &DecisionRules,
			category: u32,
		) -> DispatchResult {
			Self::verify_vote_ticket(&decision_id, &voter, &ticket)?;
			ensure!(
				!VoteNullifiers::<T>::contains_key(decision_id, ticket.nullifier),
				Error::<T>::NullifierUsed
			);
			let app_version = if person_signed {
				Self::app_version_of(&attester)
			} else {
				BoundedVec::default()
			};
			if let Some(min) = rules.min_kyc_level {
				ensure!(ticket.level >= min, Error::<T>::RequirementNotMet);
			}
			let green = Self::three_v_green(
				ticket.level,
				ticket.gateway_id,
				person_signed,
				&attester,
				&app_version,
			);
			if rules.require_three_v {
				ensure!(green, Error::<T>::RequirementNotMet);
			}
			if let Some(log) = VoteLog::<T>::get(decision_id) {
				VoteLog::<T>::insert(decision_id, Self::next_vote_log(&log, &voter, &commitment, kind));
			}
			Votes::<T>::insert(
				decision_id,
				&voter,
				VoteRecord { commitment, kind, recorded_at: frame_system::Pallet::<T>::block_number() },
			);
			VoteCount::<T>::insert(decision_id, count);
			CertifiedVotes::<T>::insert(
				decision_id,
				&voter,
				CertifiedVoteRecord {
					nullifier: ticket.nullifier,
					level: ticket.level,
					over_18: ticket.over_18,
					attester: ticket.attester.clone(),
					counts_as_national: ticket.counts_as_national,
					gateway_id: ticket.gateway_id,
					person_signed,
					app_version,
				},
			);
			VoteNullifiers::<T>::insert(decision_id, ticket.nullifier, ());
			CertifiedVoteTicketNonces::<T>::insert(&voter, ticket.nonce.saturating_add(1));
			if green {
				ThreeVVoteCount::<T>::mutate(decision_id, |n| *n = n.saturating_add(1));
			}
			Self::note_certified_vote_bucket(decision_id, category, ticket.counts_as_national);
			Self::deposit_event(Event::VoteRecorded {
				decision_id,
				voter: voter.clone(),
				commitment,
				kind,
			});
			Self::deposit_event(Event::VoteThreeV {
				decision_id,
				voter,
				nullifier: ticket.nullifier,
				level: ticket.level,
				attester: ticket.attester,
				gateway_id: ticket.gateway_id,
				person_signed,
				counts_as_national: ticket.counts_as_national,
			});
			Ok(())
		}

		fn finish_certified_trust(
			app: T::AccountId,
			truster: T::AccountId,
			trusted: T::AccountId,
			category: u32,
			action: TrustAction,
			nonce: u32,
			ticket: Option<CertifiedTrustTicket<T::AccountId, T::Signature>>,
			person_signed: bool,
		) -> DispatchResult {
			let key = (truster.clone(), trusted.clone(), category);
			match action {
				TrustAction::Give => {
					let ticket = ticket.ok_or(Error::<T>::BadTicketSignature)?;
					ensure!(Categories::<T>::contains_key(category), Error::<T>::UnknownCategory);
					ensure!(!TrustEdges::<T>::contains_key(&key), Error::<T>::AlreadyTrusted);
					Self::verify_trust_ticket(&truster, &trusted, category, nonce, &ticket)?;
					ensure!(!TrustNullifiers::<T>::contains_key(ticket.nullifier), Error::<T>::NullifierUsed);
					Self::note_trust_change(&app, &key, Self::certified_trust_call_weight())?;
					TrustEdges::<T>::insert(&key, frame_system::Pallet::<T>::block_number());
					Self::count_trust(&key, Some(&app));
					let app_version = if person_signed {
						Self::app_version_of(&app)
					} else {
						BoundedVec::default()
					};
					CertifiedTrusts::<T>::insert(
						&key,
						CertifiedTrustRecord {
							nullifier: ticket.nullifier,
							level: ticket.level,
							over_18: ticket.over_18,
							attester: ticket.attester.clone(),
							gateway_id: ticket.gateway_id,
							person_signed,
							app_version,
						},
					);
					TrustNullifiers::<T>::insert(ticket.nullifier, ());
					CertifiedCategoryUse::<T>::mutate(category, |n| *n = n.saturating_add(1));
					let categories = TrustPairs::<T>::get(&trusted, &truster);
					TrustPairs::<T>::insert(&trusted, &truster, categories.saturating_add(1));
					if categories == 0 {
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_add(1));
						T::OnTrustChanged::pair_added(&truster, &trusted);
					}
					Self::deposit_event(Event::TrustThreeV {
						truster: truster.clone(),
						trusted: trusted.clone(),
						category,
						nullifier: ticket.nullifier,
						level: ticket.level,
						attester: ticket.attester,
						gateway_id: ticket.gateway_id,
						person_signed,
					});
				},
				TrustAction::Revoke => {
					ensure!(TrustEdges::<T>::contains_key(&key), Error::<T>::TrustNotFound);
					ensure!(CertifiedTrusts::<T>::contains_key(&key), Error::<T>::TrustNotFound);
					Self::note_trust_change(&app, &key, Self::certified_trust_call_weight())?;
					TrustEdges::<T>::remove(&key);
					Self::count_trust(&key, None);
					Self::drop_certified_or_uncertified_trust(&key);
					let categories = TrustPairs::<T>::get(&trusted, &truster).saturating_sub(1);
					if categories == 0 {
						TrustPairs::<T>::remove(&trusted, &truster);
						TrustReceived::<T>::mutate(&trusted, |n| *n = n.saturating_sub(1));
						T::OnTrustChanged::pair_removed(&truster, &trusted);
					} else {
						TrustPairs::<T>::insert(&trusted, &truster, categories);
					}
				},
			}
			let next = nonce.checked_add(1).ok_or(Error::<T>::Overflow)?;
			TrustNonces::<T>::insert(&truster, next);
			Self::deposit_event(Event::TrustRecorded { truster, trusted, category, action, nonce });
			Ok(())
		}

		/// Next value of a decision's vote log.
		pub fn next_vote_log(log: &Hash32, voter: &T::AccountId, commitment: &Hash32, kind: VoteKind) -> Hash32 {
			let mut buf = Vec::with_capacity(VOTE_LOG_CONTEXT.len() + 32 + 32 + 32 + 1);
			buf.extend_from_slice(VOTE_LOG_CONTEXT);
			buf.extend_from_slice(log);
			buf.extend_from_slice(voter.encode().as_slice());
			buf.extend_from_slice(commitment);
			buf.extend_from_slice(&kind.encode());
			blake2_256(&buf)
		}
	}
}
