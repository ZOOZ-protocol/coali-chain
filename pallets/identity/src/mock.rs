use crate as pallet_identity;
use alloc::vec::Vec;
use frame_support::{
	derive_impl, parameter_types,
	traits::{ConstU128, Contains},
};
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
	pub const ChainTag: [u8; 8] = *b"id-test1";
	pub const MaxKycDuration: u64 = TEN_YEARS_MS;
	pub const MaxGatewayNameLen: u32 = 64;
	pub const MaxAppVersionLen: u32 = 32;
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
pub const TEN_YEARS_MS: u64 = 10 * 365 * 24 * 60 * 60 * 1_000;

pub fn set_now(ms: u64) {
	Now::set(ms);
}

pub fn pair(seed: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(&format!("//{seed}"), None).expect("valid seed")
}

pub fn account(p: &sr25519::Pair) -> AccountId32 {
	AccountId32::from(p.public().0)
}

pub fn gateway_pair() -> sr25519::Pair {
	pair("Gateway")
}
pub fn app_owner_pair() -> sr25519::Pair {
	pair("AppOwner")
}
pub fn app_attester_pair() -> sr25519::Pair {
	pair("AppAttester")
}
pub fn stranger_pair() -> sr25519::Pair {
	pair("Stranger")
}
pub fn kyc_a_pair() -> sr25519::Pair {
	pair("KycA")
}
pub fn kyc_b_pair() -> sr25519::Pair {
	pair("KycB")
}

pub fn gateway() -> AccountId32 {
	account(&gateway_pair())
}
pub fn app_owner() -> AccountId32 {
	account(&app_owner_pair())
}
pub fn app_attester() -> AccountId32 {
	account(&app_attester_pair())
}
pub fn stranger() -> AccountId32 {
	account(&stranger_pair())
}
pub fn kyc_a() -> AccountId32 {
	account(&kyc_a_pair())
}
pub fn kyc_b() -> AccountId32 {
	account(&kyc_b_pair())
}

parameter_types! {
	pub static CurrentGateway: AccountId32 = gateway();
	pub static ExtraIdentityAttesters: Vec<AccountId32> = vec![];
}

pub struct GatewayAttesters;
impl Contains<AccountId32> for GatewayAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == CurrentGateway::get() || ExtraIdentityAttesters::get().iter().any(|x| x == who)
	}
}

pub struct MockBenchmarkHelper;
impl pallet_identity::BenchmarkHelper<AccountId32> for MockBenchmarkHelper {
	fn allow_identity_attester(who: &AccountId32) {
		ExtraIdentityAttesters::mutate(|v| {
			if !v.iter().any(|x| x == who) {
				v.push(who.clone());
			}
		});
	}
}

pub fn rotate_gateway(who: AccountId32) {
	CurrentGateway::set(who);
}

impl pallet_identity::Config for Test {
	type AdminOrigin = EnsureRoot<AccountId32>;
	type IsIdentityAttester = GatewayAttesters;
	type Time = MockTime;
	type Signature = MultiSignature;
	type Signer = MultiSigner;
	type ChainTag = ChainTag;
	type MaxCompanyLen = MaxCompanyLen;
	type MaxAttestationsPerAddress = MaxAttestationsPerAddress;
	type MaxUncertifiedAttestationsPerAddress = MaxUncertifiedAttestationsPerAddress;
	type MaxKycDuration = MaxKycDuration;
	type Currency = Balances;
	type RuntimeHoldReason = RuntimeHoldReason;
	type AppDeposit = AppDeposit;
	type MaxGatewayNameLen = MaxGatewayNameLen;
	type MaxAppVersionLen = MaxAppVersionLen;
	type BenchmarkHelper = MockBenchmarkHelper;
}

pub fn consent_expiry() -> u64 {
	Now::get().saturating_add(3_600_000)
}

pub fn consent(app_id: u32, owner: &AccountId32, attester: &sr25519::Pair) -> MultiSignature {
	consent_until(app_id, owner, attester, consent_expiry())
}

pub fn consent_until(
	app_id: u32,
	owner: &AccountId32,
	attester: &sr25519::Pair,
	expires_at: u64,
) -> MultiSignature {
	let payload = pallet_identity::Pallet::<Test>::attester_consent_payload(
		app_id,
		owner,
		&account(attester),
		expires_at,
	);
	MultiSignature::Sr25519(attester.sign(&payload))
}

pub fn bind_attester(owner: AccountId32, app_id: u32, attester: &sr25519::Pair) {
	frame_support::assert_ok!(Identity::set_app_attester(
		RuntimeOrigin::signed(owner.clone()),
		app_id,
		account(attester),
		consent_expiry(),
		consent(app_id, &owner, attester),
	));
}

pub fn new_test_ext() -> sp_io::TestExternalities {
	let mut storage = frame_system::GenesisConfig::<Test>::default().build_storage().unwrap();
	pallet_balances::GenesisConfig::<Test> {
		balances: vec![
			(gateway(), 1_000 * UNIT),
			(app_owner(), 1_000 * UNIT),
			(app_attester(), 1_000 * UNIT),
			(stranger(), 1_000 * UNIT),
			(kyc_a(), 1_000 * UNIT),
			(kyc_b(), 1_000 * UNIT),
		],
		..Default::default()
	}
	.assimilate_storage(&mut storage)
	.unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.register_extension(sp_keystore::KeystoreExt::new(sp_keystore::testing::MemoryKeystore::new()));
	ext.execute_with(|| {
		System::set_block_number(1);
		set_now(START);
		CurrentGateway::set(gateway());
	});
	ext
}
