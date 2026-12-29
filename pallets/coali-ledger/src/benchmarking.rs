//! Benchmarks of the ledger calls that apps send in volume.
//!
//! `cargo build --release --features runtime-benchmarks`, then
//! `coali-node benchmark pallet --runtime <wasm> --genesis-builder=runtime --pallet pallet_coali_ledger
//!  --extrinsic '*' --steps 50 --repeat 20 --output pallets/coali-ledger/src/weights.rs
//!  --template .maintain/frame-weight-template.hbs`

use super::*;
use alloc::vec;
use frame_benchmarking::v2::*;
use frame_support::{traits::Get, BoundedVec};
use frame_system::RawOrigin;
use sp_core::{crypto::KeyTypeId, sr25519};
use sp_runtime::traits::IdentifyAccount;

const KEY: KeyTypeId = KeyTypeId(*b"bnch");

fn attester<T: Config>() -> T::AccountId {
	let who: T::AccountId = whitelisted_caller();
	Attesters::<T>::insert(&who, ());
	Electorate::<T>::insert(&who, u32::MAX);
	who
}

/// An end of voting the chain accepts now.
fn ends<T: Config>() -> u64 {
	Pallet::<T>::now().saturating_add(T::MinVotingPeriod::get()).saturating_add(1)
}

/// A fresh sr25519 key in the benchmark keystore, as an account.
fn key<T: Config>() -> (sr25519::Public, T::AccountId)
where
	T::Signer: From<sr25519::Public>,
{
	let public = sp_io::crypto::sr25519_generate(KEY, None);
	(public, T::Signer::from(public).into_account())
}

fn sign<T: Config>(public: &sr25519::Public, msg: &[u8]) -> T::Signature
where
	T::Signature: From<sr25519::Signature>,
{
	sp_io::crypto::sr25519_sign(KEY, public, msg).expect("key in keystore").into()
}

/// Deterministic RNG for ML-DSA keygen/sign inside WASM benchmarks (no `getrandom`).
struct BenchRng {
	seed: [u8; 32],
	ctr: u64,
}

impl BenchRng {
	fn new(seed: [u8; 32]) -> Self {
		Self { seed, ctr: 0 }
	}
}

impl rand_core::RngCore for BenchRng {
	fn next_u32(&mut self) -> u32 {
		let mut b = [0u8; 4];
		self.fill_bytes(&mut b);
		u32::from_le_bytes(b)
	}
	fn next_u64(&mut self) -> u64 {
		let mut b = [0u8; 8];
		self.fill_bytes(&mut b);
		u64::from_le_bytes(b)
	}
	fn fill_bytes(&mut self, dest: &mut [u8]) {
		for b in dest.iter_mut() {
			let i = (self.ctr as usize) % 32;
			*b = self.seed[i] ^ (self.ctr as u8).wrapping_mul(31);
			self.ctr = self.ctr.wrapping_add(1);
		}
	}
	fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
		self.fill_bytes(dest);
		Ok(())
	}
}

impl rand_core::CryptoRng for BenchRng {}

fn mldsa_hybrid<T: Config>(
	public: &sr25519::Public,
	payload: &[u8],
	mldsa_pk: [u8; ML_DSA_65_PK_LEN],
	mldsa_sig: [u8; ML_DSA_65_SIG_LEN],
) -> UserProof<T::Signature>
where
	T::Signature: From<sr25519::Signature>,
{
	UserProof::Hybrid {
		classic: sign::<T>(public, payload),
		mldsa_pk: mldsa_pk.to_vec().try_into().expect("pk len"),
		mldsa_sig: mldsa_sig.to_vec().try_into().expect("sig len"),
	}
}

fn hybrid_vote_proof<T: Config>(
	public: &sr25519::Public,
	voter: &T::AccountId,
	commitment: &Hash32,
) -> UserProof<T::Signature>
where
	T::Signature: From<sr25519::Signature>,
{
	use fips204::traits::{KeyGen, SerDes, Signer as MlDsaSigner};
	let mut rng = BenchRng::new([7u8; 32]);
	let (pk, sk) = fips204::ml_dsa_65::KG::try_keygen_with_rng(&mut rng).expect("ml-dsa keygen");
	let mldsa_pk = pk.into_bytes();
	let payload =
		Pallet::<T>::vote_payload_v2(&[1; 16], voter, commitment, VoteKind::Direct, &mldsa_pk);
	let mldsa_sig = sk.try_sign_with_rng(&mut rng, &payload, &[]).expect("ml-dsa sign");
	mldsa_hybrid::<T>(public, &payload, mldsa_pk, mldsa_sig)
}

fn hybrid_trust_proof<T: Config>(
	public: &sr25519::Public,
	truster: &T::AccountId,
	trusted: &T::AccountId,
	category: u32,
) -> UserProof<T::Signature>
where
	T::Signature: From<sr25519::Signature>,
{
	use fips204::traits::{KeyGen, SerDes, Signer as MlDsaSigner};
	let mut rng = BenchRng::new([9u8; 32]);
	let (pk, sk) = fips204::ml_dsa_65::KG::try_keygen_with_rng(&mut rng).expect("ml-dsa keygen");
	let mldsa_pk = pk.into_bytes();
	let payload =
		Pallet::<T>::trust_payload_v2(truster, trusted, category, TrustAction::Give, 0, &mldsa_pk);
	let mldsa_sig = sk.try_sign_with_rng(&mut rng, &payload, &[]).expect("ml-dsa sign");
	mldsa_hybrid::<T>(public, &payload, mldsa_pk, mldsa_sig)
}

fn content(len: u32) -> BoundedVec<u8, MaxContentLen> {
	vec![b'a'; len as usize].try_into().expect("within MaxContentLen")
}

fn register<T: Config>(who: &T::AccountId, id: DecisionId) {
	Pallet::<T>::register_decision(RawOrigin::Signed(who.clone()).into(), id, content(100), 1, ends::<T>(), u32::MAX)
		.expect("registered");
}

/// Position category `prime_minister`, so a certified vote also writes the national counter.
fn register_position<T: Config>(who: &T::AccountId, id: DecisionId) {
	Pallet::<T>::register_decision(RawOrigin::Signed(who.clone()).into(), id, content(100), 24, ends::<T>(), u32::MAX)
		.expect("registered");
}

/// Canonical totals of about `len` bytes adding up to `votes`.
fn totals(len: u32, votes: u32) -> BoundedVec<u8, MaxTotalsLen> {
	let mut out = alloc::format!("{{\"a\":{votes}");
	let mut i = 0u32;
	while (out.len() as u32) + 16 < len {
		out.push_str(&alloc::format!(",\"b{i:06}\":0"));
		i += 1;
	}
	out.push('}');
	out.into_bytes().try_into().expect("within MaxTotalsLen")
}

#[benchmarks(where T::Signer: From<sr25519::Public>, T::Signature: From<sr25519::Signature>)]
mod benchmarks {
	use super::*;

	#[benchmark]
	fn register_decision(l: Linear<10, { MaxContentLen::get() }>) {
		let who = attester::<T>();
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], content(l), 1, ends::<T>(), 1_000);
		assert!(Decisions::<T>::contains_key([1; 16]));
	}

	#[benchmark]
	fn record_vote() {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		let (public, voter) = key::<T>();
		let commitment = [7u8; 32];
		let sig = hybrid_vote_proof::<T>(&public, &voter, &commitment);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], voter.clone(), commitment, VoteKind::Direct, sig);
		assert!(Votes::<T>::contains_key([1; 16], &voter));
	}

	#[benchmark]
	fn record_trust() {
		let who = attester::<T>();
		let (public, truster) = key::<T>();
		let trusted: T::AccountId = account("trusted", 0, 0);
		let sig = hybrid_trust_proof::<T>(&public, &truster, &trusted, 1);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), truster.clone(), trusted.clone(), 1, TrustAction::Give, 0, sig);
		assert_eq!(TrustReceived::<T>::get(&trusted), 1);
	}

	fn hybrid_ticket_proof<T: Config>(
		public: &sr25519::Public,
		payload_classic: &[u8],
		hybrid_payload: impl Fn(&[u8; ML_DSA_65_PK_LEN]) -> alloc::vec::Vec<u8>,
	) -> UserProof<T::Signature>
	where
		T::Signature: From<sr25519::Signature>,
	{
		use fips204::traits::{KeyGen, SerDes, Signer as MlDsaSigner};
		let mut rng = BenchRng::new([11u8; 32]);
		let (pk, sk) = fips204::ml_dsa_65::KG::try_keygen_with_rng(&mut rng).expect("ml-dsa keygen");
		let mldsa_pk = pk.into_bytes();
		let payload = hybrid_payload(&mldsa_pk);
		let mldsa_sig = sk.try_sign_with_rng(&mut rng, &payload, &[]).expect("ml-dsa sign");
		let _ = payload_classic;
		mldsa_hybrid::<T>(public, &payload, mldsa_pk, mldsa_sig)
	}

	#[benchmark]
	fn record_certified_vote() {
		let who = attester::<T>();
		register_position::<T>(&who, [1; 16]);
		T::BenchmarkHelper::certify_person_sign(&who);
		let (public, voter) = key::<T>();
		let commitment = [7u8; 32];
		let voter_signature = hybrid_vote_proof::<T>(&public, &voter, &commitment);
		let (issuer_public, issuer) = key::<T>();
		T::BenchmarkHelper::allow_ticket_issuer(&issuer);
		let gateway_id = T::BenchmarkHelper::approve_gateway(&issuer);
		let mut ticket = CertifiedVoteTicket {
			nullifier: [9u8; 32],
			level: 3,
			over_18: true,
			attester: issuer.clone(),
			counts_as_national: true,
			gateway_id,
			nonce: 0,
			expires_at: Pallet::<T>::now().saturating_add(3_600_000),
			signature: UserProof::Classic(sign::<T>(&issuer_public, b"x")),
		};
		ticket.signature = hybrid_ticket_proof::<T>(
			&issuer_public,
			&[],
			|pk| Pallet::<T>::certified_vote_ticket_payload_hybrid(&[1; 16], &voter, &ticket, pk),
		);
		#[extrinsic_call]
		_(
			RawOrigin::Signed(who),
			[1; 16],
			voter.clone(),
			commitment,
			VoteKind::Direct,
			voter_signature,
			ticket,
		);
		assert!(Votes::<T>::contains_key([1; 16], &voter));
		assert_eq!(ThreeVVoteCount::<T>::get([1; 16]), 1);
		assert_eq!(CertifiedNationalVoteCount::<T>::get([1; 16]), 1);
	}

	#[benchmark]
	fn record_certified_trust() {
		let who = attester::<T>();
		T::BenchmarkHelper::certify_person_sign(&who);
		let (public, truster) = key::<T>();
		T::BenchmarkHelper::mark_verified(&truster);
		let trusted: T::AccountId = account("trusted", 0, 0);
		let truster_signature = hybrid_trust_proof::<T>(&public, &truster, &trusted, 24);
		let (issuer_public, issuer) = key::<T>();
		T::BenchmarkHelper::allow_ticket_issuer(&issuer);
		let gateway_id = T::BenchmarkHelper::approve_gateway(&issuer);
		let mut ticket = CertifiedTrustTicket {
			nullifier: [8u8; 32],
			level: 3,
			over_18: true,
			attester: issuer.clone(),
			gateway_id,
			nonce: 0,
			expires_at: Pallet::<T>::now().saturating_add(3_600_000),
			signature: UserProof::Classic(sign::<T>(&issuer_public, b"x")),
		};
		ticket.signature = hybrid_ticket_proof::<T>(
			&issuer_public,
			&[],
			|pk| Pallet::<T>::certified_trust_ticket_payload_hybrid(&truster, &trusted, 24, &ticket, pk),
		);
		#[extrinsic_call]
		_(
			RawOrigin::Signed(who),
			truster.clone(),
			trusted.clone(),
			24,
			TrustAction::Give,
			0,
			truster_signature,
			Some(ticket),
		);
		assert_eq!(TrustReceived::<T>::get(&trusted), 1);
		assert!(TrustEdgeApp::<T>::contains_key((truster, trusted, 24)));
	}

	#[benchmark]
	fn publish_snapshot(l: Linear<10, { MaxTotalsLen::get() }>) {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		VoteCount::<T>::insert([1; 16], 5);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], 0, [3; 32], totals(l, 5), false);
		assert!(Snapshots::<T>::contains_key([1; 16], 0));
	}

	#[benchmark]
	fn publish_content(l: Linear<10, { MaxContentLen::get() }>) {
		let who = attester::<T>();
		let c = content(l);
		Decisions::<T>::insert(
			[1; 16],
			DecisionInfo {
				content_hash: blake2_256(&c),
				category: 1,
				registered_by: who.clone(),
				registered_at: 0u32.into(),
				closed: false,
			},
		);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], c);
		assert!(DecisionContent::<T>::contains_key([1; 16]));
	}

	#[benchmark]
	fn publish_totals(l: Linear<10, { MaxTotalsLen::get() }>) {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		let t = totals(l, 0);
		Snapshots::<T>::insert(
			[1; 16],
			0,
			SnapshotInfo { merkle_root: [0; 32], totals_hash: blake2_256(&t), is_final: false, published_at: 0u32.into() },
		);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], 0, t);
		assert!(SnapshotTotals::<T>::contains_key([1; 16], 0));
	}

	#[benchmark]
	fn raise_max_voters() {
		let who = attester::<T>();
		Pallet::<T>::register_decision(RawOrigin::Signed(who.clone()).into(), [1; 16], content(100), 1, ends::<T>(), 10)
			.expect("registered");
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], 20);
		assert_eq!(DecisionRulesOf::<T>::get([1; 16]).map(|r| r.max_voters), Some(20));
	}

	#[benchmark]
	fn set_rules() {
		let who = attester::<T>();
		Decisions::<T>::insert(
			[1; 16],
			DecisionInfo { content_hash: [0; 32], category: 1, registered_by: who.clone(), registered_at: 0u32.into(), closed: false },
		);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], ends::<T>(), 1_000);
		assert!(DecisionRulesOf::<T>::contains_key([1; 16]));
	}

	#[benchmark]
	fn reveal_votes(n: Linear<1, { T::MaxRevealsPerCall::get() }>) {
		let who = attester::<T>();
		Decisions::<T>::insert(
			[1; 16],
			DecisionInfo { content_hash: [0; 32], category: 1, registered_by: who.clone(), registered_at: 0u32.into(), closed: true },
		);
		let mut reveals = vec![];
		for i in 0..n {
			let voter: T::AccountId = account("voter", i, 0);
			let option: BoundedVec<u8, MaxOptionLen> = alloc::format!("option-{}", i % 30).into_bytes().try_into().unwrap();
			let salt = [b'a'; 64];
			Votes::<T>::insert(
				[1; 16],
				&voter,
				VoteRecord { commitment: commitment_of(&[1; 16], &option, &salt), kind: VoteKind::Direct, recorded_at: 0u32.into() },
			);
			reveals.push(Reveal { voter, option, salt });
		}
		VoteCount::<T>::insert([1; 16], n);
		FinalSnapshot::<T>::insert([1; 16], 0);
		SnapshotTotals::<T>::insert([1; 16], 0, totals(1_000, n));
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], reveals);
		assert_eq!(RevealedCount::<T>::get([1; 16]), n);
	}

	#[benchmark]
	fn add_attester() {
		let who: T::AccountId = account("app", 0, 0);
		#[extrinsic_call]
		_(RawOrigin::Root, who.clone());
		assert!(Attesters::<T>::contains_key(&who));
	}

	#[benchmark]
	fn remove_attester() {
		let who: T::AccountId = account("app", 0, 0);
		Attesters::<T>::insert(&who, ());
		#[extrinsic_call]
		_(RawOrigin::Root, who.clone());
		assert!(!Attesters::<T>::contains_key(&who));
	}


	#[benchmark]
	fn record_vote_by_app() {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		let (_public, voter) = key::<T>();
		let commitment = [7u8; 32];
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], voter.clone(), commitment, VoteKind::Direct);
		assert!(Votes::<T>::contains_key([1; 16], &voter));
	}

	#[benchmark]
	fn record_certified_vote_by_app() {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		let (_public, voter) = key::<T>();
		let commitment = [7u8; 32];
		let (issuer_public, issuer) = key::<T>();
		T::BenchmarkHelper::allow_ticket_issuer(&issuer);
		let mut ticket = CertifiedVoteTicket {
			nullifier: [9u8; 32],
			level: 3,
			over_18: true,
			attester: issuer.clone(),
			counts_as_national: false,
			gateway_id: 0,
			nonce: 0,
			expires_at: Pallet::<T>::now().saturating_add(3_600_000),
			signature: UserProof::Classic(sign::<T>(&issuer_public, b"x")),
		};
		ticket.signature = hybrid_ticket_proof::<T>(
			&issuer_public,
			&[],
			|pk| Pallet::<T>::certified_vote_ticket_payload_hybrid(&[1; 16], &voter, &ticket, pk),
		);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], voter.clone(), commitment, VoteKind::Direct, ticket);
		assert!(Votes::<T>::contains_key([1; 16], &voter));
	}

	#[benchmark]
	fn record_trust_by_app() {
		let who = attester::<T>();
		let (_public, truster) = key::<T>();
		let trusted: T::AccountId = account("trusted", 0, 0);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), truster.clone(), trusted.clone(), 1, TrustAction::Give, 0);
		assert_eq!(TrustReceived::<T>::get(&trusted), 1);
	}

	#[benchmark]
	fn record_certified_trust_by_app() {
		let who = attester::<T>();
		let (_public, truster) = key::<T>();
		let trusted: T::AccountId = account("trusted", 0, 0);
		let (issuer_public, issuer) = key::<T>();
		T::BenchmarkHelper::allow_ticket_issuer(&issuer);
		let mut ticket = CertifiedTrustTicket {
			nullifier: [8u8; 32],
			level: 3,
			over_18: true,
			attester: issuer.clone(),
			gateway_id: 0,
			nonce: 0,
			expires_at: Pallet::<T>::now().saturating_add(3_600_000),
			signature: UserProof::Classic(sign::<T>(&issuer_public, b"x")),
		};
		ticket.signature = hybrid_ticket_proof::<T>(
			&issuer_public,
			&[],
			|pk| Pallet::<T>::certified_trust_ticket_payload_hybrid(&truster, &trusted, 1, &ticket, pk),
		);
		#[extrinsic_call]
		_(
			RawOrigin::Signed(who),
			truster.clone(),
			trusted.clone(),
			1,
			TrustAction::Give,
			0,
			Some(ticket),
		);
		assert_eq!(TrustReceived::<T>::get(&trusted), 1);
	}

	#[benchmark]
	fn set_decision_requirements() {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], Some(1), false);
		assert_eq!(DecisionRulesOf::<T>::get([1; 16]).map(|r| r.min_kyc_level), Some(Some(1)));
	}

	#[benchmark]
	fn change_ends_at() {
		let who = attester::<T>();
		register::<T>(&who, [1; 16]);
		let later = ends::<T>().saturating_add(1);
		#[extrinsic_call]
		_(RawOrigin::Signed(who), [1; 16], later);
		assert_eq!(DecisionRulesOf::<T>::get([1; 16]).and_then(|r| r.ends_at), Some(later));
	}

	#[benchmark]
	fn seed_catalog_batch(l: Linear<1, 50>) {
		CatalogSeedCursor::<T>::put(0);
		#[extrinsic_call]
		_(RawOrigin::Root, l);
		assert!(CatalogSeedCursor::<T>::get() > 0);
	}

	#[benchmark]
	fn set_hybrid_required() {
		#[extrinsic_call]
		_(RawOrigin::Root, true);
		assert!(HybridRequired::<T>::get());
	}

	impl_benchmark_test_suite!(Pallet, crate::mock::new_test_ext(), crate::mock::Test);
}
