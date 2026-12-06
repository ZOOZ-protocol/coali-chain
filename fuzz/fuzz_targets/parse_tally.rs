//! Fuzz `pallet_coali_ledger::parse_tally` / `parse_totals`: no panic; accepted ⇒ canonical.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pallet_coali_ledger::{parse_tally, parse_totals};

fn is_canonical(pairs: &[(&[u8], u64)], input: &[u8]) -> bool {
	let mut s = Vec::with_capacity(input.len());
	s.push(b'{');
	for (i, (k, v)) in pairs.iter().enumerate() {
		if i > 0 {
			s.push(b',');
		}
		s.push(b'"');
		s.extend_from_slice(k);
		s.push(b'"');
		s.push(b':');
		s.extend_from_slice(v.to_string().as_bytes());
	}
	s.push(b'}');
	s == input
}

fuzz_target!(|data: &[u8]| {
	let parsed = parse_tally(data);
	if let Some(pairs) = parsed {
		assert!(
			is_canonical(&pairs, data),
			"non-canonical accepted: {:?}",
			String::from_utf8_lossy(data)
		);
		let _ = parse_totals(data);
	}
});
