use crate as pallet_identity;
use frame_support::{
	derive_impl, parameter_types,
	traits::{ConstU128, Contains},
};
use frame_system::EnsureRoot;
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
	pub type Balances = pallet_balances::Pallet<Test>;

	#[runtime::pallet_index(2)]
	pub type Identity = pallet_identity::Pallet<Test>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for Test {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
	type AccountData = pallet_balances::AccountData<u128>;
}

#[derive_impl(pallet_balances::config_preludes::TestDefaultConfig)]
impl pallet_balances::Config for Test {
	type Balance = u128;
	type AccountStore = System;
	type ExistentialDeposit = ConstU128<ED>;
	type RuntimeHoldReason = RuntimeHoldReason;
}

parameter_types! {
	pub const MaxCompanyLen: u32 = 64;
	pub const MaxAttestationsPerAddress: u32 = 16;
	pub const MaxUncertifiedAttestationsPerAddress: u32 = 8;
	pub const AppDeposit: u128 = 100 * UNIT;
	pub static Now: u64 = 1_800_000_000_000;
}

pub struct MockTime;
impl frame_support::traits::UnixTime for MockTime {
	fn now() -> core::time::Duration {
		core::time::Duration::from_millis(Now::get())
	}
}

pub const UNIT: u128 = 1_000_000_000;
pub const ED: u128 = 1_000_000;
pub const START: u64 = 1_800_000_000_000;
pub const EXPIRY: u64 = START + 86_400_000;

pub fn set_now(ms: u64) {
	Now::set(ms);
}

pub const GATEWAY: AccountId32 = AccountId32::new([1u8; 32]);
pub const APP_OWNER: AccountId32 = AccountId32::new([2u8; 32]);
pub const APP_ATTESTER: AccountId32 = AccountId32::new([3u8; 32]);
pub const STRANGER: AccountId32 = AccountId32::new([4u8; 32]);
pub const KYC_A: AccountId32 = AccountId32::new([10u8; 32]);
pub const KYC_B: AccountId32 = AccountId32::new([11u8; 32]);

pub struct GatewayAttesters;
impl Contains<AccountId32> for GatewayAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == GATEWAY
	}
}

impl pallet_identity::Config for Test {
	type AdminOrigin = EnsureRoot<AccountId32>;
	type IsIdentityAttester = GatewayAttesters;
	type Time = MockTime;
	type MaxCompanyLen = MaxCompanyLen;
	type MaxAttestationsPerAddress = MaxAttestationsPerAddress;
	type MaxUncertifiedAttestationsPerAddress = MaxUncertifiedAttestationsPerAddress;
	type Currency = Balances;
	type RuntimeHoldReason = RuntimeHoldReason;
	type AppDeposit = AppDeposit;
}

pub fn new_test_ext() -> sp_io::TestExternalities {
	let mut storage = frame_system::GenesisConfig::<Test>::default().build_storage().unwrap();
	pallet_balances::GenesisConfig::<Test> {
		balances: vec![
			(GATEWAY, 1_000 * UNIT),
			(APP_OWNER, 1_000 * UNIT),
			(APP_ATTESTER, 1_000 * UNIT),
			(STRANGER, 1_000 * UNIT),
			(KYC_A, 1_000 * UNIT),
			(KYC_B, 1_000 * UNIT),
		],
		..Default::default()
	}
	.assimilate_storage(&mut storage)
	.unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.execute_with(|| {
		System::set_block_number(1);
		set_now(START);
	});
	ext
}
