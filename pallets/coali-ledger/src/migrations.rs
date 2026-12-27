//! Storage migrations.

use crate::*;
use codec::DecodeAll;
use frame_support::{migrations::VersionedMigration, pallet_prelude::*, traits::UncheckedOnRuntimeUpgrade};

/// v0 -> v1: records the storage layout of runtime 204 (decision rules, vote log, snapshot
/// proofs, electorate, reveals). That upgrade only added items and left the existing ones as they
/// were, so there is nothing to translate; decisions registered before it get their rules through
/// `set_rules`.
pub struct InnerMigrateV0ToV1<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV0ToV1<T> {
	fn on_runtime_upgrade() -> Weight {
		Weight::zero()
	}
}

pub type MigrateV0ToV1<T> =
	VersionedMigration<0, 1, InnerMigrateV0ToV1<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;

/// v1 -> v2 (runtime 207): the category registry is seeded with `DEFAULT_CATEGORIES` (ids
/// already registered are kept) and the per-category trust counts are computed from the trust
/// edges. Trust in a position recorded before belongs to the app that recorded it; edges do not
/// say which, so with a single attester (the testnet today) it is that one, otherwise those
/// edges are counted like domains (and leave that count when revoked).
pub struct InnerMigrateV1ToV2<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV1ToV2<T> {
	fn on_runtime_upgrade() -> Weight {
		let mut reads = 0u64;
		let mut writes = 0u64;

		for (id, key, domain) in DEFAULT_CATEGORIES {
			reads += 1;
			if Categories::<T>::contains_key(id) {
				continue;
			}
			let kind = if domain.is_some() { CategoryKind::Position } else { CategoryKind::Domain };
			let key = BoundedVec::truncate_from(key.to_vec());
			let info = CategoryInfo { kind, domain: *domain, key, country: None };
			Categories::<T>::insert(id, info.clone());
			Pallet::<T>::put_category_index(*id, &info);
			writes += 2;
		}

		let mut attesters = Attesters::<T>::iter_keys();
		let sole_app = match (attesters.next(), attesters.next()) {
			(Some(app), None) => Some(app),
			_ => None,
		};
		reads += 2;

		let edges: alloc::vec::Vec<_> = TrustEdges::<T>::iter_keys().collect();
		reads += edges.len() as u64;
		for (truster, trusted, category) in edges {
			let key = (truster, trusted, category);
			match &sole_app {
				Some(app) => Pallet::<T>::count_trust(&key, Some(app)),
				None => {
					CategoryUse::<T>::mutate(category, |n| *n = n.saturating_add(1));
					TrustReceivedIn::<T>::mutate(&key.1, category, |n| *n = n.saturating_add(1));
				},
			}
			reads += 2;
			writes += 3;
		}
		T::DbWeight::get().reads_writes(reads, writes)
	}
}

pub type MigrateV1ToV2<T> =
	VersionedMigration<1, 2, InnerMigrateV1ToV2<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;

/// Category record before the country field (storage v2).
#[derive(Encode, Decode, Clone)]
pub struct CategoryInfoV2 {
	pub kind: CategoryKind,
	pub domain: Option<u32>,
	pub key: BoundedVec<u8, MaxCategoryKeyLen>,
}

/// v2 -> v3: every existing category stays readable. Positions keep `country: None` until the
/// foundation sets one. Votes, trusts and category ids are not rewritten.
pub struct InnerMigrateV2ToV3<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV2ToV3<T> {
	fn on_runtime_upgrade() -> Weight {
		let mut reads = 0u64;
		let mut writes = 0u64;
		let ids: alloc::vec::Vec<u32> = Categories::<T>::iter_keys().collect();
		for id in ids {
			reads += 1;
			let key = Categories::<T>::hashed_key_for(id);
			let Some(raw) = frame_support::storage::unhashed::get_raw(&key) else { continue };
			if CategoryInfo::decode_all(&mut &raw[..]).is_ok() {
				continue;
			}
			let Ok(old) = CategoryInfoV2::decode_all(&mut &raw[..]) else { continue };
			Categories::<T>::insert(
				id,
				CategoryInfo { kind: old.kind, domain: old.domain, key: old.key, country: None },
			);
			writes += 1;
		}
		T::DbWeight::get().reads_writes(reads, writes)
	}
}

pub type MigrateV2ToV3<T> =
	VersionedMigration<2, 3, InnerMigrateV2ToV3<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;

/// v3 -> v4: the lookup registry is rebuilt and the original 12 positions get country IL
/// if they have none. The public catalog is not inserted here: it is added afterwards in
/// sudo batches, so the upgrade block stays light. Existing ids, keys, votes and trusts
/// stay as they are.
pub struct InnerMigrateV3ToV4<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV3ToV4<T> {
	fn on_runtime_upgrade() -> Weight {
		let (index_reads, index_writes) = Pallet::<T>::rebuild_category_index();
		let mut reads = index_reads;
		let mut writes = index_writes;

		for (id, _, domain) in DEFAULT_CATEGORIES {
			if domain.is_none() {
				continue;
			}
			reads += 1;
			if let Some(mut info) = Categories::<T>::get(id) {
				if info.kind == CategoryKind::Position && info.country.is_none() {
					Pallet::<T>::drop_category_index(&info);
					info.country = Some(DEFAULT_POSITION_COUNTRY);
					Categories::<T>::insert(id, info.clone());
					Pallet::<T>::put_category_index(*id, &info);
					writes += 3;
				}
			}
		}

		T::DbWeight::get().reads_writes(reads, writes)
	}
}

pub type MigrateV3ToV4<T> =
	VersionedMigration<3, 4, InnerMigrateV3ToV4<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;

/// v4 -> v5 (runtime 217): votes and trusts already on chain have no certified ticket, so
/// they enter the uncertified counts. Certified counts stay empty. Existing ids, votes and
/// trusts are not rewritten.
pub struct InnerMigrateV4ToV5<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV4ToV5<T> {
	fn on_runtime_upgrade() -> Weight {
		let mut reads = 0u64;
		let mut writes = 0u64;

		let decisions: alloc::vec::Vec<_> = VoteCount::<T>::iter().collect();
		reads += decisions.len() as u64;
		for (decision_id, count) in decisions {
			UncertifiedVoteCount::<T>::insert(decision_id, count);
			writes += 1;
		}

		let _ = UncertifiedCategoryUse::<T>::clear(u32::MAX, None);
		let edges: alloc::vec::Vec<_> = TrustEdges::<T>::iter_keys().collect();
		reads += edges.len() as u64;
		for key in edges {
			if CertifiedTrusts::<T>::contains_key(&key) {
				continue;
			}
			UncertifiedCategoryUse::<T>::mutate(key.2, |n| *n = n.saturating_add(1));
			writes += 1;
		}

		T::DbWeight::get().reads_writes(reads, writes)
	}
}

pub type MigrateV4ToV5<T> =
	VersionedMigration<4, 5, InnerMigrateV4ToV5<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;

/// Decision rules before the 3 V requirements (storage v5).
#[derive(Encode, Decode, Clone)]
pub struct DecisionRulesV5 {
	pub ends_at: Option<u64>,
	pub max_voters: u32,
}

/// Certified vote tags before 3 V (storage v5).
#[derive(Encode, Decode, Clone)]
pub struct CertifiedVoteRecordV5<AccountId> {
	pub nullifier: Hash32,
	pub level: u8,
	pub over_18: bool,
	pub attester: AccountId,
	pub counts_as_national: bool,
	pub weight_millis: u32,
}

/// Certified trust tags before 3 V (storage v5).
#[derive(Encode, Decode, Clone)]
pub struct CertifiedTrustRecordV5<AccountId> {
	pub nullifier: Hash32,
	pub level: u8,
	pub over_18: bool,
	pub attester: AccountId,
	pub weight_millis: u32,
}

/// v5 -> v6: decision rules gain open requirements. Existing certified records
/// keep their ticket tags and migrate with the third V grey (`person_signed`
/// stored, `app_version` empty). Live 213 votes have no ticket: they stay in
/// `VoteCount` with all three V grey. `ThreeVVoteCount` starts at 0.
pub struct InnerMigrateV5ToV6<T>(core::marker::PhantomData<T>);

impl<T: Config> UncheckedOnRuntimeUpgrade for InnerMigrateV5ToV6<T> {
	fn on_runtime_upgrade() -> Weight {
		let mut reads = 0u64;
		let mut writes = 0u64;

		let ids: alloc::vec::Vec<_> = DecisionRulesOf::<T>::iter_keys().collect();
		reads += ids.len() as u64;
		for id in ids {
			let key = DecisionRulesOf::<T>::hashed_key_for(id);
			let Some(raw) = frame_support::storage::unhashed::get_raw(&key) else { continue };
			if DecisionRules::decode_all(&mut &raw[..]).is_ok() {
				continue;
			}
			let Ok(old) = DecisionRulesV5::decode_all(&mut &raw[..]) else { continue };
			DecisionRulesOf::<T>::insert(
				id,
				DecisionRules {
					ends_at: old.ends_at,
					max_voters: old.max_voters,
					min_kyc_level: None,
					require_three_v: false,
				},
			);
			writes += 1;
		}

		let votes: alloc::vec::Vec<_> = CertifiedVotes::<T>::iter_keys().collect();
		reads += votes.len() as u64;
		for (decision_id, voter) in votes {
			let key = CertifiedVotes::<T>::hashed_key_for(decision_id, &voter);
			let Some(raw) = frame_support::storage::unhashed::get_raw(&key) else { continue };
			if CertifiedVoteRecord::<T::AccountId>::decode_all(&mut &raw[..]).is_ok() {
				continue;
			}
			let Ok(old) = CertifiedVoteRecordV5::<T::AccountId>::decode_all(&mut &raw[..]) else {
				continue;
			};
			CertifiedVotes::<T>::insert(
				decision_id,
				voter,
				CertifiedVoteRecord {
					nullifier: old.nullifier,
					level: old.level,
					over_18: old.over_18,
					attester: old.attester,
					counts_as_national: old.counts_as_national,
					gateway_id: 0,
					person_signed: true,
					app_version: BoundedVec::default(),
				},
			);
			writes += 1;
		}

		let trusts: alloc::vec::Vec<_> = CertifiedTrusts::<T>::iter_keys().collect();
		reads += trusts.len() as u64;
		for key_t in trusts {
			let key = CertifiedTrusts::<T>::hashed_key_for(&key_t);
			let Some(raw) = frame_support::storage::unhashed::get_raw(&key) else { continue };
			if CertifiedTrustRecord::<T::AccountId>::decode_all(&mut &raw[..]).is_ok() {
				continue;
			}
			let Ok(old) = CertifiedTrustRecordV5::<T::AccountId>::decode_all(&mut &raw[..]) else {
				continue;
			};
			CertifiedTrusts::<T>::insert(
				&key_t,
				CertifiedTrustRecord {
					nullifier: old.nullifier,
					level: old.level,
					over_18: old.over_18,
					attester: old.attester,
					gateway_id: 0,
					person_signed: true,
					app_version: BoundedVec::default(),
				},
			);
			writes += 1;
		}

		T::DbWeight::get().reads_writes(reads, writes)
	}
}

pub type MigrateV5ToV6<T> =
	VersionedMigration<5, 6, InnerMigrateV5ToV6<T>, Pallet<T>, <T as frame_system::Config>::DbWeight>;
