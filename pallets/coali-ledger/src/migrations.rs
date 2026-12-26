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
