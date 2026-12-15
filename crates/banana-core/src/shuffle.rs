/// Fisher-Yates with SplitMix64. Rejection sampling avoids modulo bias.
pub(crate) fn shuffle<T>(items: &mut [T], mut seed: u64) {
    for upper in (1..items.len()).rev() {
        let bound = (upper + 1) as u64;
        let threshold = bound.wrapping_neg() % bound;
        let index = loop {
            seed = seed.wrapping_add(0x9e3779b97f4a7c15);
            let mut value = seed;
            value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
            value ^= value >> 31;
            if value >= threshold {
                break (value % bound) as usize;
            }
        };
        items.swap(upper, index);
    }
}
