use crate as pallet_coali_ledger;
use alloc::vec::Vec;
use frame_support::{derive_impl, parameter_types, traits::Contains};
use frame_system::EnsureRoot;
use sp_core::{sr25519, Pair};
use sp_runtime::{traits::IdentityLookup, AccountId32, BuildStorage, MultiSignature, MultiSigner};

type Block = frame_system::mocking::MockBlock<Test>;

#[frame_support::runtime]
mod runtime {
	#[runtime::runtime]
	#[runtime::derive(
		RuntimeCall,
		RuntimeEvent,
		RuntimeError,
		RuntimeOrigin,
		RuntimeFreezeReason,
		RuntimeHoldReason,
		RuntimeSlashReason,
		RuntimeLockId,
		RuntimeTask,
		RuntimeViewFunction
	)]
	pub struct Test;

	#[runtime::pallet_index(0)]
	pub type System = frame_system::Pallet<Test>;

	#[runtime::pallet_index(1)]
	pub type Ledger = pallet_coali_ledger::Pallet<Test>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for Test {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
}

frame_support::ord_parameter_types! {
	pub const IdentityAttester: AccountId32 = AccountId32::new([42; 32]);
}

pub fn identity_attester() -> AccountId32 {
	AccountId32::new([42; 32])
}

pub fn ticket_issuer_pair() -> sr25519::Pair {
	pair("TicketIssuer")
}

pub fn ticket_issuer() -> AccountId32 {
	account(&ticket_issuer_pair())
}

pub struct TicketIssuers;
impl Contains<AccountId32> for TicketIssuers {
	fn contains(who: &AccountId32) -> bool {
		*who == ticket_issuer() || ExtraTicketIssuers::get().iter().any(|x| x == who)
	}
}

pub struct MockBenchmarkHelper;
impl pallet_coali_ledger::BenchmarkHelper<AccountId32> for MockBenchmarkHelper {
	fn allow_ticket_issuer(who: &AccountId32) {
		ExtraTicketIssuers::mutate(|v| {
			if !v.iter().any(|x| x == who) {
				v.push(who.clone());
			}
		});
	}
	fn approve_gateway(who: &AccountId32) -> u32 {
		if let Some(id) = <MockThreeV as pallet_coali_ledger::ThreeVLookup<AccountId32>>::gateway_id_of(who) {
			return id;
		}
		let id = NextGatewayId::get();
		NextGatewayId::set(id.saturating_add(1));
		ExtraGateways::mutate(|v| v.push((who.clone(), id)));
		Self::allow_ticket_issuer(who);
		id
	}
	fn certify_person_sign(_app: &AccountId32) {
		PersonSignOn::set(true);
	}
	fn mark_verified(_who: &AccountId32) {}
}

parameter_types! {
	pub const ChainTag: [u8; 8] = *b"coali-t1";
	pub static Now: u64 = 0;
	pub static Removed: Vec<AccountId32> = vec![];
	pub static MaxTrustsPerBlock: u32 = 32;
	pub static TrustBlockQuota: sp_runtime::Perbill = sp_runtime::Perbill::from_percent(15);
	pub static TrustChangePeriod: u64 = 3_600_000;
	pub static PersonSignOn: bool = true;
	pub static ExtraTicketIssuers: Vec<AccountId32> = vec![];
	pub static ExtraGateways: Vec<(AccountId32, u32)> = vec![];
	pub static NextGatewayId: u32 = 2;
}

pub struct MockThreeV;
impl pallet_coali_ledger::ThreeVLookup<AccountId32> for MockThreeV {
	fn approved_gateway(id: u32) -> Option<(AccountId32, u8)> {
		if id == 1 {
			Some((ticket_issuer(), 1))
		} else {
			ExtraGateways::get().into_iter().find(|(_, gid)| *gid == id).map(|(who, _)| (who, 1))
		}
	}
	fn gateway_id_of(key: &AccountId32) -> Option<u32> {
		if *key == ticket_issuer() {
			Some(1)
		} else {
			ExtraGateways::get().into_iter().find(|(who, _)| who == key).map(|(_, id)| id)
		}
	}
	fn person_sign_version(_app: &AccountId32) -> Option<Vec<u8>> {
		if PersonSignOn::get() {
			Some(b"test".to_vec())
		} else {
			None
		}
	}
}

/// Unix time in ms set by the tests (`set_now`).
pub struct MockTime;
impl frame_support::traits::UnixTime for MockTime {
	fn now() -> core::time::Duration {
		core::time::Duration::from_millis(Now::get())
	}
}

/// Unix ms at the start of each test.
pub const START: u64 = 1_800_000_000_000;

pub fn set_now(ms: u64) {
	Now::set(ms);
}

pub struct RecordRemoval;
impl pallet_coali_ledger::OnAttesterRemoved<AccountId32> for RecordRemoval {
	fn attester_removed(who: &AccountId32) {
		Removed::mutate(|r| r.push(who.clone()));
	}
}

impl pallet_coali_ledger::Config for Test {
	type AdminOrigin = EnsureRoot<AccountId32>;
	type Signature = MultiSignature;
	type Signer = MultiSigner;
	type ChainTag = ChainTag;
	type Time = MockTime;
	type ElectorateOrigin = frame_system::EnsureSignedBy<IdentityAttester, AccountId32>;
	type MinVotingPeriod = frame_support::traits::ConstU64<3_600_000>;
	type VoteGrace = frame_support::traits::ConstU64<86_400_000>;
	type MaxRevealsPerCall = frame_support::traits::ConstU32<100>;
	type MaxTrustsPerBlock = MaxTrustsPerBlock;
	type TrustBlockQuota = TrustBlockQuota;
	type TrustChangePeriod = TrustChangePeriod;
	type OnTrustChanged = ();
	type OnAttesterRemoved = RecordRemoval;
	type IsCertifiedTicketIssuer = TicketIssuers;
	type CertifiedTicketPq = ();
	type MaxTicketTtl = frame_support::traits::ConstU64<86_400_000>;
	type ThreeV = MockThreeV;
	type BenchmarkHelper = MockBenchmarkHelper;
	type WeightInfo = ();
}

pub fn pair(seed: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(&format!("//{seed}"), None).expect("valid seed")
}

pub fn account(p: &sr25519::Pair) -> AccountId32 {
	AccountId32::from(p.public().0)
}

pub fn attester() -> AccountId32 {
	account(&pair("Attester"))
}

pub fn new_test_ext() -> sp_io::TestExternalities {
	let mut storage = frame_system::GenesisConfig::<Test>::default().build_storage().unwrap();
	pallet_coali_ledger::GenesisConfig::<Test> { attesters: vec![attester()] }
		.assimilate_storage(&mut storage)
		.unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	// Benchmarks create sr25519 keys through the host keystore.
	ext.register_extension(sp_keystore::KeystoreExt::new(sp_keystore::testing::MemoryKeystore::new()));
	ext.execute_with(|| {
		System::set_block_number(1);
		set_now(START);
		pallet_coali_ledger::Electorate::<Test>::insert(attester(), 1_000);
	});
	ext
}
