// Shared by build.rs (which names the runtime folder at compile time) and the test in runtime.rs.

/// 16 hex chars identifying libmpv + ffmpeg. FxHash over 8-byte words: a fixed algorithm, std's
/// DefaultHasher may change between Rust releases and the name must not change with the toolchain.
#[cfg_attr(not(test), allow(dead_code))]
pub fn runtime_dir_name(mpv: &[u8], ffmpeg: &[u8]) -> String {
    let mut h: u64 = 0;
    let mut add = |w: u64| h = (h.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    for blob in [mpv, ffmpeg] {
        // The length separates the blobs, so moving bytes from one to the other changes the name.
        add(blob.len() as u64);
        let (words, rest) = blob.as_chunks::<8>();
        for w in words {
            add(u64::from_le_bytes(*w));
        }
        let mut last = [0u8; 8];
        last[..rest.len()].copy_from_slice(rest);
        add(u64::from_le_bytes(last));
    }
    // splitmix64 finalizer: spreads every input bit over all output bits.
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    format!("{:016x}", h ^ (h >> 31))
}
