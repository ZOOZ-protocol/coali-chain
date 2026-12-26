use crate as pallet_pq_keys;
use frame_support::{derive_impl, parameter_types, traits::Contains};
use frame_system::EnsureRoot;
use sp_core::{sr25519, Pair};
use sp_runtime::{traits::IdentityLookup, AccountId32, BuildStorage};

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
	pub type PqKeys = pallet_pq_keys::Pallet<Test>;

	#[runtime::pallet_index(2)]
	pub type Utility = pallet_utility::Pallet<Test>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for Test {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
}

parameter_types! {
	pub const ChainTag: [u8; 8] = *b"coali-t1";
}

pub struct LedgerAttesters;
impl Contains<AccountId32> for LedgerAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == account(&pair("LedgerAttester"))
	}
}

pub struct IdentityAttesters;
impl Contains<AccountId32> for IdentityAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == account(&pair("IdentityAttester"))
	}
}

impl pallet_pq_keys::Config for Test {
	type ChainTag = ChainTag;
	type AdminOrigin = EnsureRoot<AccountId32>;
	type IsLedgerAttester = LedgerAttesters;
	type IsIdentityAttester = IdentityAttesters;
	type CallProxyReal = ();
	type WeightInfo = ();
}

impl pallet_utility::Config for Test {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeCall = RuntimeCall;
	type PalletsOrigin = OriginCaller;
	type WeightInfo = ();
}

pub fn pair(seed: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(&format!("//{seed}"), None).expect("valid seed")
}

pub fn account(p: &sr25519::Pair) -> AccountId32 {
	AccountId32::from(p.public().0)
}

pub fn new_test_ext() -> sp_io::TestExternalities {
	let storage = frame_system::GenesisConfig::<Test>::default().build_storage().unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.execute_with(|| System::set_block_number(1));
	ext
}
