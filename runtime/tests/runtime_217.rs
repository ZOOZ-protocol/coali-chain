//! Local runtime 217 checks. No setCode, no live chain.
//! The live 213 counts (237 decisions, 34 trusts) and the relayer replay on the real
//! Israel 3 / Emunify queues wait for a fork rehearsal.

use codec::Encode;
use coali_runtime::{
	AccountId, BuildStorage, CoaliLedger, Identity, Runtime, RuntimeGenesisConfig, RuntimeOrigin,
	System, UNIT,
};
use frame_support::{
	assert_noop, assert_ok,
	traits::{GetStorageVersion, OnRuntimeUpgrade, StorageVersion},
	BoundedVec,
};
use pallet_coali_ledger::{
	CertifiedVoteCount, CertifiedVoteTicket, DecisionId, TrustAction, UncertifiedVoteCount, UserProof,
	VoteCount, VoteKind, VoteNullifiers, CATALOG_POSITIONS, DEFAULT_CATEGORIES,
};
use sp_core::{sr25519, Pair};
use sp_runtime::MultiSignature;

const START_MS: u64 = 1_800_000_000_000;
const ENDS_MS: u64 = START_MS + 7_200_000;
const EXPIRY_MS: u64 = START_MS + 86_400_000;
const D1: DecisionId = [1; 16];
const CONTENT: &[u8] = br#"{"options":[{"id":"no","text":"No"},{"id":"yes","text":"Yes"}],"question":"Q?"}"#;
const PRIME_MINISTER: u32 = 24;

fn key(path: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(path, None).expect("valid derivation path")
}
fn acc(p: &sr25519::Pair) -> AccountId {
	AccountId::from(p.public().0)
}
fn named(name: &str) -> AccountId {
	acc(&key(&format!("//{name}")))
}
fn attester() -> AccountId {
	named("attester")
}
fn sudo_key() -> AccountId {
	named("sudo")
}
fn kyc() -> AccountId {
	named("kyc")
}

fn bounded(bytes: &[u8]) -> BoundedVec<u8, frame_support::traits::ConstU32<8192>> {
	bytes.to_vec().try_into().unwrap()
}

fn ext() -> sp_io::TestExternalities {
	let mut g = RuntimeGenesisConfig::default();
	g.balances.balances = vec![
		(attester(), 1_000_000 * UNIT),
		(sudo_key(), 1_000_000 * UNIT),
		(kyc(), 1_000 * UNIT),
		(named("alice"), 1_000 * UNIT),
	];
	g.coali_ledger.attesters = vec![attester()];
	g.proof_of_trust.identity_attesters = vec![attester()];
	g.sudo.key = Some(sudo_key());
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		System::set_block_number(1);
		pallet_timestamp::Now::<Runtime>::put(START_MS);
		assert_ok!(CoaliLedger::set_electorate(
			RuntimeOrigin::signed(attester()),
			attester(),
			1_000
		));
	});
	ext
}

fn as_attester() -> RuntimeOrigin {
	RuntimeOrigin::signed(attester())
}

fn register() {
	assert_ok!(CoaliLedger::register_decision(
		as_attester(),
		D1,
		bounded(CONTENT),
		21,
		ENDS_MS,
		100
	));
}

fn signed_vote(seed: &str, commitment: [u8; 32]) -> (AccountId, UserProof<MultiSignature>) {
	let p = key(&format!("//{seed}"));
	let voter = acc(&p);
	let payload = CoaliLedger::vote_payload(&D1, &voter, &commitment, VoteKind::Direct);
	(voter, UserProof::Classic(MultiSignature::Sr25519(p.sign(&payload))))
}

fn signed_ticket(
	voter: &AccountId,
	nullifier: [u8; 32],
) -> CertifiedVoteTicket<AccountId, MultiSignature> {
	let issuer = key("//attester");
	let mut ticket = CertifiedVoteTicket {
		nullifier,
		level: 3,
		over_18: true,
		attester: attester(),
		counts_for_country: None,
		signature: UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&[0u8; 1]))),
	};
	let payload = CoaliLedger::certified_vote_ticket_payload(&D1, voter, &ticket);
	ticket.signature = UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&payload)));
	ticket
}

fn metadata_has(needle: &[u8]) -> bool {
	let meta = Runtime::metadata().encode();
	meta.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn t01_runtime_is_217_and_migrations_from_213_layout_run() {
	ext().execute_with(|| {
		assert_eq!(coali_runtime::VERSION.spec_version, 217);
		register();
		let (voter, sig) = signed_vote("mig-voter", [7; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig
		));

		// Runtime 213: 36 categories, no country field, storage v2.
		let _ = pallet_coali_ledger::Categories::<Runtime>::clear(u32::MAX, None);
		let _ = pallet_coali_ledger::CategoryByKey::<Runtime>::clear(u32::MAX, None);
		for (id, key, domain) in DEFAULT_CATEGORIES {
			let kind = if domain.is_some() {
				pallet_coali_ledger::CategoryKind::Position
			} else {
				pallet_coali_ledger::CategoryKind::Domain
			};
			let old = pallet_coali_ledger::migrations::CategoryInfoV2 {
				kind,
				domain: *domain,
				key: BoundedVec::truncate_from(key.to_vec()),
			};
			frame_support::storage::unhashed::put(
				&pallet_coali_ledger::Categories::<Runtime>::hashed_key_for(id),
				&old,
			);
		}
		UncertifiedVoteCount::<Runtime>::remove(D1);
		StorageVersion::new(2).put::<pallet_coali_ledger::Pallet<Runtime>>();

		pallet_coali_ledger::migrations::MigrateV2ToV3::<Runtime>::on_runtime_upgrade();
		pallet_coali_ledger::migrations::MigrateV3ToV4::<Runtime>::on_runtime_upgrade();
		pallet_coali_ledger::migrations::MigrateV4ToV5::<Runtime>::on_runtime_upgrade();

		assert_eq!(pallet_coali_ledger::Pallet::<Runtime>::on_chain_storage_version(), 5);
		assert!(pallet_coali_ledger::Votes::<Runtime>::contains_key(D1, &voter));
		assert_eq!(VoteCount::<Runtime>::get(D1), 1);
		assert_eq!(UncertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(CertifiedVoteCount::<Runtime>::get(D1), 0);
	});
}

#[test]
fn t02_catalog_lots_reach_6977() {
	ext().execute_with(|| {
		let _ = pallet_coali_ledger::Categories::<Runtime>::clear(u32::MAX, None);
		let _ = pallet_coali_ledger::CategoryByKey::<Runtime>::clear(u32::MAX, None);
		for (id, key, domain) in DEFAULT_CATEGORIES {
			let kind = if domain.is_some() {
				pallet_coali_ledger::CategoryKind::Position
			} else {
				pallet_coali_ledger::CategoryKind::Domain
			};
			let country = if domain.is_some() { Some(*b"IL") } else { None };
			let info = pallet_coali_ledger::CategoryInfo {
				kind,
				domain: *domain,
				key: BoundedVec::truncate_from(key.to_vec()),
				country,
			};
			pallet_coali_ledger::Categories::<Runtime>::insert(id, info);
		}
		assert_eq!(
			pallet_coali_ledger::Categories::<Runtime>::iter().count(),
			DEFAULT_CATEGORIES.len()
		);
		let mut lots = 0u32;
		while pallet_coali_ledger::Categories::<Runtime>::iter().count()
			< DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len()
		{
			assert_ok!(CoaliLedger::seed_catalog_batch(RuntimeOrigin::root(), 200));
			lots += 1;
			assert!(lots <= 40, "catalog should finish in lots of 200");
		}
		assert_eq!(
			pallet_coali_ledger::Categories::<Runtime>::iter().count() as u32,
			6977
		);
		assert_eq!(lots, 35);
	});
}

#[test]
fn t03_no_person_code_or_person_country_on_chain() {
	ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(attester()),
			kyc(),
			3,
			true,
			EXPIRY_MS
		));
		let rec = &pallet_identity::KycAttestations::<Runtime>::get(kyc())[0];
		assert_eq!(rec.level, 3);
		assert!(rec.over_18);
		assert_eq!(rec.expires_at, EXPIRY_MS);
		assert!(!metadata_has(b"PersonCode"));
		assert!(!metadata_has(b"person_code"));
		assert!(!metadata_has(b"PersonOf"));
		assert!(!metadata_has(b"CountriesOf"));
	});
}

#[test]
fn t04_position_countries_are_present() {
	ext().execute_with(|| {
		let pm = pallet_coali_ledger::Categories::<Runtime>::get(PRIME_MINISTER).unwrap();
		assert_eq!(pm.country, Some(*b"IL"));
		let catalog = pallet_coali_ledger::Categories::<Runtime>::get(CATALOG_POSITIONS[0].0).unwrap();
		assert_eq!(catalog.country, Some(CATALOG_POSITIONS[0].3));
		assert!(pallet_coali_ledger::Categories::<Runtime>::get(1).unwrap().country.is_none());
	});
}

#[test]
fn t05_existing_decisions_votes_and_trusts_survive_as_uncertified() {
	ext().execute_with(|| {
		register();
		let (voter, sig) = signed_vote("keep-voter", [7; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig
		));
		let trusted = named("trusted");
		let truster_pair = key("//truster");
		let truster = acc(&truster_pair);
		let payload =
			CoaliLedger::trust_payload(&truster, &trusted, 21, TrustAction::Give, 0);
		let sig = UserProof::Classic(MultiSignature::Sr25519(truster_pair.sign(&payload)));
		assert_ok!(CoaliLedger::record_trust(
			as_attester(),
			truster.clone(),
			trusted.clone(),
			21,
			TrustAction::Give,
			0,
			sig
		));

		UncertifiedVoteCount::<Runtime>::remove(D1);
		pallet_coali_ledger::UncertifiedCategoryUse::<Runtime>::remove(21);
		StorageVersion::new(4).put::<pallet_coali_ledger::Pallet<Runtime>>();
		pallet_coali_ledger::migrations::MigrateV4ToV5::<Runtime>::on_runtime_upgrade();

		assert!(pallet_coali_ledger::Decisions::<Runtime>::contains_key(D1));
		assert!(pallet_coali_ledger::Votes::<Runtime>::contains_key(D1, &voter));
		assert!(pallet_coali_ledger::TrustEdges::<Runtime>::contains_key((
			truster, trusted, 21
		)));
		assert_eq!(UncertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(CertifiedVoteCount::<Runtime>::get(D1), 0);
		assert_eq!(pallet_coali_ledger::UncertifiedCategoryUse::<Runtime>::get(21), 1);
		assert_eq!(pallet_coali_ledger::CertifiedCategoryUse::<Runtime>::get(21), 0);
	});
}

#[test]
fn t06_certified_ticket_then_second_vote_same_nullifier_refused() {
	ext().execute_with(|| {
		register();
		let (voter, sig) = signed_vote("cert-a", [7; 32]);
		let ticket = signed_ticket(&voter, [9; 32]);
		assert_ok!(CoaliLedger::record_certified_vote(
			as_attester(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(CertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(UncertifiedVoteCount::<Runtime>::get(D1), 0);
		assert!(VoteNullifiers::<Runtime>::contains_key(D1, [9; 32]));

		let (other, sig2) = signed_vote("cert-b", [8; 32]);
		let ticket2 = signed_ticket(&other, [9; 32]);
		assert_noop!(
			CoaliLedger::record_certified_vote(
				as_attester(),
				D1,
				other,
				[8; 32],
				VoteKind::Direct,
				sig2,
				ticket2
			),
			pallet_coali_ledger::Error::<Runtime>::NullifierUsed
		);
	});
}

#[test]
fn t07_uncertified_vote_is_counted_as_written() {
	ext().execute_with(|| {
		register();
		let (voter, sig) = signed_vote("plain", [7; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			voter,
			[7; 32],
			VoteKind::Direct,
			sig
		));
		assert_eq!(VoteCount::<Runtime>::get(D1), 1);
		assert_eq!(UncertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(CertifiedVoteCount::<Runtime>::get(D1), 0);
	});
}

#[test]
fn t08_classic_relayer_vote_path_still_records() {
	ext().execute_with(|| {
		register();
		// Same classic proof the live relayers send today.
		let (voter, sig) = signed_vote("relayer-path", [7; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			voter,
			[7; 32],
			VoteKind::Direct,
			sig
		));
		assert_eq!(VoteCount::<Runtime>::get(D1), 1);
	});
}

#[test]
fn t09_two_counts_are_readable_side_by_side() {
	ext().execute_with(|| {
		register();
		let (plain, plain_sig) = signed_vote("side-u", [1; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			plain,
			[1; 32],
			VoteKind::Direct,
			plain_sig
		));
		let (voter, sig) = signed_vote("side-c", [2; 32]);
		let ticket = signed_ticket(&voter, [3; 32]);
		assert_ok!(CoaliLedger::record_certified_vote(
			as_attester(),
			D1,
			voter,
			[2; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(CertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(UncertifiedVoteCount::<Runtime>::get(D1), 1);
		assert_eq!(VoteCount::<Runtime>::get(D1), 2);
	});
}

#[test]
fn t10_snapshot_totals_add_up_to_certified_and_uncertified_votes() {
	ext().execute_with(|| {
		register();
		let (plain, plain_sig) = signed_vote("snap-u", [1; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			plain,
			[1; 32],
			VoteKind::Direct,
			plain_sig
		));
		let (voter, sig) = signed_vote("snap-c", [2; 32]);
		let ticket = signed_ticket(&voter, [3; 32]);
		assert_ok!(CoaliLedger::record_certified_vote(
			as_attester(),
			D1,
			voter,
			[2; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		let totals: BoundedVec<u8, frame_support::traits::ConstU32<2048>> =
			br#"{"yes":2}"#.to_vec().try_into().unwrap();
		assert_ok!(CoaliLedger::publish_snapshot(
			as_attester(),
			D1,
			0,
			[1; 32],
			totals,
			false
		));
		assert_eq!(
			pallet_coali_ledger::SnapshotProofs::<Runtime>::get(D1, 0)
				.unwrap()
				.vote_count,
			2
		);
	});
}

#[test]
fn t11_holder_erases_kyc_and_old_votes_stay() {
	ext().execute_with(|| {
		register();
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(attester()),
			kyc(),
			3,
			true,
			EXPIRY_MS
		));
		let (voter, sig) = signed_vote("erase-voter", [7; 32]);
		assert_ok!(CoaliLedger::record_vote(
			as_attester(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig
		));
		assert_noop!(
			Identity::erase_kyc(RuntimeOrigin::signed(named("alice"))),
			pallet_identity::Error::<Runtime>::UnknownKyc
		);
		assert_ok!(Identity::erase_kyc(RuntimeOrigin::signed(kyc())));
		assert!(pallet_identity::KycAttestations::<Runtime>::get(kyc()).is_empty());
		assert!(pallet_coali_ledger::Votes::<Runtime>::contains_key(D1, &voter));
		assert_eq!(VoteCount::<Runtime>::get(D1), 1);
		assert_eq!(pallet_identity::NextAttestationId::<Runtime>::get(kyc()), 1);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(attester()),
			kyc(),
			2,
			true,
			EXPIRY_MS
		));
		assert_eq!(
			pallet_identity::KycAttestations::<Runtime>::get(kyc())[0].attestation_id,
			1
		);
	});
}

#[test]
fn t12_open_app_cannot_block_certified_kyc() {
	ext().execute_with(|| {
		let owner = named("alice");
		let spam = named("spam-attester");
		let company: BoundedVec<u8, coali_runtime::configs::IdentityMaxCompanyLen> =
			b"OpenApp".to_vec().try_into().unwrap();
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company));
		assert_ok!(Identity::set_app_attester(RuntimeOrigin::signed(owner), 0, spam.clone()));
		for _ in 0..8 {
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(spam.clone()),
				kyc(),
				1,
				true,
				EXPIRY_MS
			));
		}
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(spam), kyc(), 1, true, EXPIRY_MS),
			pallet_identity::Error::<Runtime>::TooManyUncertifiedAttestations
		);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(attester()),
			kyc(),
			3,
			true,
			EXPIRY_MS
		));
		let list = pallet_identity::KycAttestations::<Runtime>::get(kyc());
		assert_eq!(list.len(), 9);
		assert!(list[8].certified_zooz);
	});
}
