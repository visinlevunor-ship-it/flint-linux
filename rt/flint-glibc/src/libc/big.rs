//! Numbers with 320 bits of precision, and the elementary and special functions on them. This is
//! where the long double (64-bit significand) and _Float128 (113-bit) functions come from: a
//! result that is right to nearly 300 bits and then rounded once is the correctly rounded one in
//! all but astronomically rare cases. It takes microseconds instead of nanoseconds, which is the
//! right trade for functions few programs call and that should not be wrong.

const N: usize = 5;

/// ±0.m × 2^exp, where the top bit of m is set (m is little-endian); zero has m = 0.
#[derive(Clone, Copy, Debug)]
pub struct Big {
    pub neg: bool,
    pub exp: i64,
    pub m: [u64; N],
}

const PI: Big = Big { neg: false, exp: 2, m: [0x514a08798e3404de, 0x020bbea63b139b22, 0x29024e088a67cc74, 0xc4c6628b80dc1cd1, 0xc90fdaa22168c234] };
const LN2: Big = Big { neg: false, exp: 0, m: [0xe7b876206debac98, 0x8a0d175b8baafa2b, 0x40f343267298b62d, 0xc9e3b39803f2f6af, 0xb17217f7d1cf79ab] };
/// 2/pi, 17024 bits after the point, most significant word first: enough to reduce the largest
/// long double.
static TWO_OVER_PI: [u64; 266] = [
    0xa2f9836e4e441529, 0xfc2757d1f534ddc0, 0xdb6295993c439041, 0xfe5163abdebbc561, 0xb7246e3a424dd2e0,
    0x06492eea09d1921c, 0xfe1deb1cb129a73e, 0xe88235f52ebb4484, 0xe99c7026b45f7e41, 0x3991d639835339f4,
    0x9c845f8bbdf9283b, 0x1ff897ffde05980f, 0xef2f118b5a0a6d1f, 0x6d367ecf27cb09b7, 0x4f463f669e5fea2d,
    0x7527bac7ebe5f17b, 0x3d0739f78a5292ea, 0x6bfb5fb11f8d5d08, 0x56033046fc7b6bab, 0xf0cfbc209af4361d,
    0xa9e391615ee61b08, 0x6599855f14a06840, 0x8dffd8804d732731, 0x06061556ca73a8c9, 0x60e27bc08c6b47c4,
    0x19c367cddce8092a, 0x8359c4768b961ca6, 0xddaf44d15719053e, 0xa5ff07053f7e33e8, 0x32c2de4f98327dbb,
    0xc33d26ef6b1e5ef8, 0x9f3a1f35caf27f1d, 0x87f121907c7c246a, 0xfa6ed5772d30433b, 0x15c614b59d19c3c2,
    0xc4ad414d2c5d000c, 0x467d862d71e39ac6, 0x9b0062337cd2b497, 0xa7b4d55537f63ed7, 0x1810a3fc764d2a9d,
    0x64abd770f87c6357, 0xb07ae715175649c0, 0xd9d63b3884a7cb23, 0x24778ad623545ab9, 0x1f001b0af1dfce19,
    0xff319f6a1e666157, 0x9947fbacd87f7eb7, 0x652289e83260bfe6, 0xcdc4ef09366cd43f, 0x5dd7de16de3b5892,
    0x9bde2822d2e88628, 0x4d58e232cac616e3, 0x08cb7de050c017a7, 0x1df35be01834132e, 0x6212830148835b8e,
    0xf57fb0adf2e91e43, 0x4a48d36710d8ddaa, 0x425faece616aa428, 0x0ab499d3f2a6067f, 0x775c83c2a3883c61,
    0x78738a5a8cafbdd7, 0x6f63a62dcbbff4ef, 0x818d67c12645ca55, 0x36d9cad2a8288d61, 0xc277c9121426049b,
    0x4612c459c444c5c8, 0x91b24df31700ad43, 0xd4e5492910d5fdfc, 0xbe00cc941eeece70, 0xf53e1380f1ecc3e7,
    0xb328f8c79405933e, 0x71c1b3092ef3450b, 0x9c12887b20ab9fb5, 0x2ec292472f327b6d, 0x550c90a7721fe76b,
    0x96cb314a1679e279, 0x4189dff49794e884, 0xe6e29731996bed88, 0x365f5f0efdbbb49a, 0x486ca46742727132,
    0x5d8db8159f09e5bc, 0x25318d3974f71c05, 0x30010c0d68084b58, 0xee2c90aa4702e774, 0x24d6bda67df77248,
    0x6eef169fa6948ef6, 0x91b45153d1f20acf, 0x3398207e4bf56863, 0xb25f3edd035d407f, 0x8985295255c06437,
    0x10d86d324832754c, 0x5bd4714e6e5445c1, 0x090b69f52ad56614, 0x9d072750045ddb3b, 0xb4c576ea17f9877d,
    0x6b49ba271d296996, 0xacccc65414ad6ae2, 0x9089d98850722cbe, 0xa4049407777030f3, 0x27fc00a871ea49c2,
    0x663de06483dd9797, 0x3fa3fd94438c860d, 0xde41319d39928c70, 0xdde7b7173bdf082b, 0x3715a0805c93805a,
    0x921110d8e80faf80, 0x6c4bffdb0f903876, 0x185915a562bbcb61, 0xb989c7bd401004f2, 0xd2277549f6b6ebbb,
    0x22dbaa140a2f2689, 0x768364333b091a94, 0x0eaa3a51c2a31dae, 0xedaf12265c4dc26d, 0x9c7a2d9756c0833f,
    0x03f6f0098c402b99, 0x316d07b43915200c, 0x5bc3d8c492f54bad, 0xc6a5ca4ecd37a736, 0xa9e69492ab6842dd,
    0xde6319ef8c76528b, 0x6837dbfcaba1ae31, 0x15dfa1ae00dafb0c, 0x664d64b705ed3065, 0x29bf56573aff47b9,
    0xf96af3be75df9328, 0x3080abf68c6615cb, 0x040622fa1de4d9a4, 0xb33d8f1b5709cd36, 0xe9424ea4be13b523,
    0x331aaaf0a8654fa5, 0xc1d20f3f0bcd785b, 0x76f923048b7b7217, 0x8953a6c6e26e6f00, 0xebef584a9bb7dac4,
    0xba66aacfcf761d02, 0xd12df1b1c1998c77, 0xadc3da4886a05df7, 0xf480c62ff0ac9aec, 0xddbc5c3f6dded01f,
    0xc790b6db2a3a25a3, 0x9aaf009353ad0457, 0xb6b42d297e804ba7, 0x07da0eaa76a1597b, 0x2a12162db7dcfde5,
    0xfafedb89fdbe896c, 0x76e4fca90670803e, 0x156e85ff87fd073e, 0x2833676186182aea, 0xbd4dafe7b36e6d8f,
    0x3967955bbf3148d7, 0x8416df30432dc735, 0x6125ce70c9b8cb30, 0xfd6cbfa200a4e46c, 0x05a0dd5a476f21d2,
    0x1262845cb9496170, 0xe0566b0152993755, 0x50b7d51ec4f1335f, 0x6e13e4305da92e85, 0xc3b21d3632a1a4b7,
    0x08d4b1ea21f716e4, 0x698f77ff2780030c, 0x2d408da0cd4f99a5, 0x20d3a2b30a5d2f42, 0xf9b4cbda11d0be7d,
    0xc1db9bbd17ab81a2, 0xca5c6a0817552e55, 0x0027f0147f8607e1, 0x640b148d4196debe, 0x872afddab6256b34,
    0x897bfef3059ebfb9, 0x4f6a68a82a4a5ac4, 0x4fbcf82d985ad795, 0xc7f48d4d0da63a20, 0x5f57a4b13f149538,
    0x800120cc86dd71b6, 0xdec9f560bf11654d, 0x6b0701acb08cd0c0, 0xb24855510efb1ec3, 0x72953b06a33540c0,
    0x7bdc06cc45e0fa29, 0x4ec8cad641f3e8de, 0x647cd8649b31bed9, 0xc397a4d45877c5e3, 0x6913daf03c3aba46,
    0x18465f7555f5bdd2, 0xc6926e5d2eaced44, 0x0e423e1c87c461e9, 0xfd29f3d6e7ca7c22, 0x35916fc5e0088dd7,
    0xffe26a6ec6fdb0c1, 0x0893745d7cb2ad6b, 0x9d6ecd7b723e6a11, 0xc6a9cff7df7329ba, 0xc9b55100b70db2e2,
    0x24ba74607de58ad8, 0x742c150d0c188194, 0x667e162901767a9f, 0xbefdfdef4556367e, 0xd913d9ecb9ba8bfc,
    0x97c427a831c36ef1, 0x36c59456a8d8b5a8, 0xb40ecccf2d891234, 0x576f89562ce3ce99, 0xb920d6aa5e6b9c2a,
    0x3ecc5f114a0bfdfb, 0xf4e16d3b8e2c86e2, 0x84d4e9a9b4fcd1ee, 0xefc9352e61392f44, 0x2138c8d91b0afc81,
    0x6a4afbd81c2f84b4, 0x538c994ecc2254dc, 0x552ad6c6c096190b, 0xb8701a649569605a, 0x26ee523f0f117f11,
    0xb5f4f5cbfc2dbc34, 0xeebc34cc5de8605e, 0xdd9b8e67ef3392b8, 0x17c99b5861bc57e1, 0xc68351103ed84871,
    0xdddd1c2da118af46, 0x2c21d7f359987ad9, 0xc0549efa864ffc06, 0x56ae79e536228922, 0xad38dc9367aae855,
    0x3826829be7caa40d, 0x51b133990ed7a948, 0x0569f0b265a7887f, 0x974c8836d1f9b392, 0x214a827b21cf98dc,
    0x9f405547dc3a74e1, 0x42eb67df9dfe5fd4, 0x5ea4677b7aacbaa2, 0xf65523882b55ba41, 0x086e59862a218347,
    0x39e6e389d49ee540, 0xfb49e956ffca0f1c, 0x8a59c52bfa94c5c1, 0xd3cfc50fae5adb86, 0xc5476243853b8621,
    0x94792c8761107b4c, 0x2a1a2c8012bf4390, 0x2688893c78e4c4a8, 0x7bdbe5c23ac4eaf4, 0x268a67f7bf920d2b,
    0xa365b1933d0b7cbd, 0xdc51a463dd27dde1, 0x6919949a9529a828, 0xce68b4ed09209f44, 0xca984e638270237c,
    0x7e32b90f8ef5a7e7, 0x561408f1212a9db5, 0x4d7e6f5119a5abf9, 0xb5d6df8261dd9602, 0x36169f3ac4a1a283,
    0x6ded727a8d39a9b8, 0x825c326b5b2746ed, 0x34007700d255f4fc, 0x4d59018071e0e13f, 0x89b295f364a8f1ae,
    0xa74b38fc4ceab2bb, 0x47270babc3a734ba, 0x6052dd34f8563aeb, 0x7e8a31bb365895b7, 0x47f7a994c3aad392,
    0x251e7f3ed8974ebb,
];
/// B(2k) / (2k (2k-1)) for k = 1, 2, ...: Stirling's series.
static STIRLING: [Big; 40] = [
    Big { neg: false, exp: -3, m: [0xaaaaaaaaaaaaaaab, 0xaaaaaaaaaaaaaaaa, 0xaaaaaaaaaaaaaaaa, 0xaaaaaaaaaaaaaaaa, 0xaaaaaaaaaaaaaaaa] },
    Big { neg: true, exp: -8, m: [0x60b60b60b60b60b6, 0xb60b60b60b60b60b, 0x0b60b60b60b60b60, 0x60b60b60b60b60b6, 0xb60b60b60b60b60b] },
    Big { neg: false, exp: -10, m: [0x00d00d00d00d00d0, 0xd00d00d00d00d00d, 0x0d00d00d00d00d00, 0x00d00d00d00d00d0, 0xd00d00d00d00d00d] },
    Big { neg: true, exp: -10, m: [0xc09c09c09c09c09c, 0x9c09c09c09c09c09, 0x09c09c09c09c09c0, 0xc09c09c09c09c09c, 0x9c09c09c09c09c09] },
    Big { neg: false, exp: -10, m: [0x9c0372a3c5631fe4, 0x8f158c7f91ab8753, 0xfe46ae1d4e700dca, 0x7539c0372a3c5631, 0xdca8f158c7f91ab8] },
    Big { neg: true, exp: -9, m: [0x86ccc9e3e40fb558, 0x586ccc9e3e40fb55, 0x5586ccc9e3e40fb5, 0xb5586ccc9e3e40fb, 0xfb5586ccc9e3e40f] },
    Big { neg: false, exp: -7, m: [0x20d20d20d20d20d2, 0xd20d20d20d20d20d, 0x0d20d20d20d20d20, 0x20d20d20d20d20d2, 0xd20d20d20d20d20d] },
    Big { neg: true, exp: -5, m: [0x36587a9cbee10325, 0x2547698badcff214, 0x1436587a9cbee103, 0x032547698badcff2, 0xf21436587a9cbee1] },
    Big { neg: false, exp: -2, m: [0x33ffd0c3b7f4b1c1, 0xffd0c3b7f4b1c0f0, 0xd0c3b7f4b1c0f033, 0xc3b7f4b1c0f033ff, 0xb7f4b1c0f033ffd0] },
    Big { neg: true, exp: 1, m: [0xe7312cc3ea60748b, 0xb3808c0f9cf6dedc, 0x48b14c1f4aa70223, 0xedce7312cc3ea607, 0xb23b3808c0f9cf6d] },
    Big { neg: false, exp: 4, m: [0xe9ea72219167002d, 0xa7a9c886459c00b4, 0x9ea72219167002d3, 0x7a9c886459c00b4e, 0xd672219167002d3a] },
    Big { neg: true, exp: 8, m: [0xdb44a9292e6660d5, 0xb3f712eb9e07ca39, 0xb44a9292e6660d55, 0x3f712eb9e07ca39d, 0x9cd9292e6660d55b] },
    Big { neg: false, exp: 12, m: [0xa740da740da740da, 0xda740da740da740d, 0x0da740da740da740, 0x40da740da740da74, 0x8911a740da740da7] },
    Big { neg: true, exp: 16, m: [0xebd101b8d006a04b, 0x8d541cdbcbc68b5d, 0x94d92e2fd250842c, 0xff6eec24b48ff1b3, 0x8d0cc570e255bf59] },
    Big { neg: false, exp: 20, m: [0x6967b29ee369d34f, 0x96093d5ee562c084, 0xdcb00698234d582b, 0x19ee4fdc4469ccae, 0xa8d1044d3708d1c2] },
    Big { neg: true, exp: 24, m: [0xc406169abbc40617, 0x169abbc406169abb, 0xbbc406169abbc406, 0x06169abbc406169a, 0xe8844d8a169abbc4] },
    Big { neg: false, exp: 29, m: [0x6f31219dbcc48677, 0x76f31219dbcc4867, 0x676f31219dbcc486, 0x8676f31219dbcc48, 0xb694d07b219dbcc4] },
    Big { neg: true, exp: 34, m: [0xdbb1324e3cd10484, 0xf3066b7ea521c5cd, 0xda88c0793f07a1f8, 0xa6024d5c49761634, 0xa2288cecf23376ae] },
    Big { neg: false, exp: 39, m: [0x8127350b88127351, 0x27350b88127350b8, 0x350b88127350b881, 0x0b88127350b88127, 0xa1bbcde4ea012735] },
    Big { neg: true, exp: 44, m: [0x581714af642a2436, 0x3581714af642a243, 0x43581714af642a24, 0x243581714af642a2, 0xb4005bde03d4642a] },
    Big { neg: false, exp: 49, m: [0x7d424e930f914417, 0xaac0952d3b2dcf5d, 0xeeecac9e8573ed1e, 0xc3a9e6daeae46d98, 0xde466b7c78fbaae3] },
    Big { neg: true, exp: 55, m: [0x877f7942e7457dec, 0xcbd569367a8e3a5c, 0x72037c5e151661b4, 0x40509f4fd884644b, 0x977d762877729bcb] },
    Big { neg: false, exp: 60, m: [0x4e986e10dd6c4012, 0x46ba523a04c2cb44, 0x83da6597d3226a6f, 0x0b6b0a352d4f335c, 0xe2e1337f5af0bed9] },
    Big { neg: true, exp: 66, m: [0x9209871fa77c3ae3, 0x1f50a7d30f4b3a8c, 0x09d8d881ad457156, 0xb4f92ff986cdeea2, 0xb9e094058ad89016] },
    Big { neg: false, exp: 72, m: [0xd86ba7f9aad33230, 0x0b3d95ed5188a0d9, 0x478f4715b08640e9, 0x0326ab4cc8bf3f7c, 0xa5f7eef9e71ac7c8] },
    Big { neg: true, exp: 78, m: [0x9b37647967b1c1dc, 0x071730f3c513f899, 0x694deef08cb9cebd, 0xda64925c6c86491a, 0xa0ef80e57954084c] },
    Big { neg: false, exp: 84, m: [0x32502fffebcc7550, 0x66ba7710d48231e8, 0xc758797bf4826900, 0x9790760b0ce0256e, 0xa8ebfe48da17dd99] },
    Big { neg: true, exp: 90, m: [0x2ef3ba1b5ef128b1, 0x2409b737c796cbec, 0x3ba1b5ef128b1478, 0x24c95ab56cbec2ef, 0xbf582a433556fb17] },
    Big { neg: false, exp: 96, m: [0x837d2bb83de9b8b3, 0xedfbfdaa63368772, 0x45c0eb78e86d69d5, 0x7770e67104316dcb, 0xe940b3723e6c7d0e] },
    Big { neg: true, exp: 103, m: [0xa1e0619aaa6b15cb, 0xb5c73e81cd5cee1b, 0x174b18c9bd60a7d4, 0xf8cc3b4f451835e1, 0x989a150689672663] },
    Big { neg: false, exp: 109, m: [0x8d4a245f202cc3d9, 0xd8d4a245f202cc3d, 0x3d8d4a245f202cc3, 0x58fbed95c39002cc, 0xd5cec8c0e5accfed] },
    Big { neg: true, exp: 116, m: [0x756d4ccac2a22018, 0x6d4ccac2a22017f7, 0x4ccac2a22017f775, 0x12e5b9c2738f0d8d, 0xa00536caa55d946e] },
    Big { neg: false, exp: 122, m: [0xcc135e5d9a18c246, 0x400e7586295f18d9, 0xc135e5d9a18c2463, 0x053990055e272cec, 0xff5ca480718d0478] },
    Big { neg: true, exp: 129, m: [0x8b970d80209adfa6, 0x618f6933b59eb1cc, 0x8970d80209adfa65, 0x51ce652da1ac906f, 0xd8cacde8fd425243] },
    Big { neg: false, exp: 136, m: [0xd329c3ce04b258be, 0x3609112f8d0ce908, 0x7d64c29cc515283c, 0x6d260a614ffdd36d, 0xc375bbf4bd004bf4] },
    Big { neg: true, exp: 143, m: [0x597e8319ab73d9c5, 0x2f302bb2a9ef67b0, 0x5962547774d04093, 0x39d8e8f16b379936, 0xbad33621bfb252c9] },
    Big { neg: false, exp: 150, m: [0xd012b404ad012b40, 0x12b404ad012b404a, 0xbb0f66012b404ad0, 0xf50fd61d72fe906a, 0xbcff6120e3920b45] },
    Big { neg: true, exp: 157, m: [0x378607bca4c00e90, 0xf6ab93aefd7f341c, 0xa3fe41e5230b2674, 0xf8dc79dc8231cf7e, 0xca0aafb0e0d2ad9c] },
    Big { neg: false, exp: 164, m: [0xf5ccd91419dcd2f4, 0xe3271a69e84561c8, 0x767c95d95faac26f, 0x978134fc5fbd6df4, 0xe3e6a8d1ceca9d6a] },
    Big { neg: true, exp: 172, m: [0x4c494e5297905645, 0x959d1faa42d32ef2, 0x87f8b38341b4d93f, 0xedba5116dcfeff56, 0x876f6ffd5a2b432d] },
];
const EULER: Big = Big { neg: false, exp: 0, m: [0x8e4b59fa03a9f0ee, 0x0c03df34709affbd, 0xa1cecc3af65cc019, 0xd1be3f810152cb56, 0x93c467e37db0c7a4] };

pub const ZERO: Big = Big { neg: false, exp: 0, m: [0; N] };
pub const ONE: Big = Big { neg: false, exp: 1, m: [0, 0, 0, 0, 1 << 63] };

/// Shift left by `n` < 64 bits × 8 limbs, dropping what falls off the top.
fn shl(a: &mut [u64], n: usize) {
    let (limbs, bits) = (n / 64, n % 64);
    for i in (0..a.len()).rev() {
        let hi = if i >= limbs { a[i - limbs] } else { 0 };
        let lo = if bits > 0 && i > limbs { a[i - limbs - 1] >> (64 - bits) } else { 0 };
        a[i] = hi << bits | lo;
    }
}
fn shr(a: &mut [u64], n: usize) {
    let (limbs, bits) = (n / 64, n % 64);
    let len = a.len();
    for i in 0..len {
        let lo = if i + limbs < len { a[i + limbs] } else { 0 };
        let hi = if bits > 0 && i + limbs + 1 < len { a[i + limbs + 1] << (64 - bits) } else { 0 };
        a[i] = lo >> bits | hi;
    }
}
fn leading_zeros(a: &[u64]) -> usize {
    let mut n = 0;
    for x in a.iter().rev() {
        n += x.leading_zeros() as usize;
        if *x != 0 {
            break;
        }
    }
    n
}
/// The number a × 2^(exp - 64 × a.len()), rounded down to fit.
fn normal(neg: bool, a: &mut [u64], exp: i64) -> Big {
    let z = leading_zeros(a);
    if z == 64 * a.len() {
        return Big { neg, ..ZERO };
    }
    shl(a, z);
    let mut m = [0; N];
    for (i, x) in m.iter_mut().rev().enumerate() {
        *x = if i < a.len() { a[a.len() - 1 - i] } else { 0 };
    }
    Big { neg, exp: exp - z as i64, m }
}

impl Big {
    pub fn is_zero(&self) -> bool {
        self.m[N - 1] == 0
    }
    /// m × 2^e
    pub fn new(neg: bool, m: u128, e: i64) -> Big {
        normal(neg, &mut [m as u64, (m >> 64) as u64], e + 128)
    }
    pub fn int(n: i64) -> Big {
        Big::new(n < 0, u128::from(n.unsigned_abs()), 0)
    }
    pub fn neg(self) -> Big {
        Big { neg: !self.neg, ..self }
    }
    pub fn abs(self) -> Big {
        Big { neg: false, ..self }
    }
    /// × 2^n
    pub fn scale(self, n: i64) -> Big {
        if self.is_zero() { self } else { Big { exp: self.exp + n, ..self } }
    }
    /// Compare magnitudes.
    fn bigger(&self, o: &Big) -> bool {
        if self.is_zero() || o.is_zero() {
            return !self.is_zero();
        }
        (self.exp, self.m.iter().rev().collect_cmp()) > (o.exp, o.m.iter().rev().collect_cmp())
    }
    pub fn less(self, o: Big) -> bool {
        let d = self.sub(o);
        d.neg && !d.is_zero()
    }
    pub fn add(self, o: Big) -> Big {
        let (a, b) = if self.bigger(&o) { (self, o) } else { (o, self) };
        if b.is_zero() {
            return if a.is_zero() { Big { neg: a.neg && b.neg, ..ZERO } } else { a };
        }
        let gap = a.exp - b.exp;
        let gap = gap.min(64 * (N as i64 + 1));
        // One limb for the carry, and one below for the bits shifted out.
        let (mut x, mut y) = ([0u64; N + 2], [0u64; N + 2]);
        x[1..=N].copy_from_slice(&a.m);
        y[1..=N].copy_from_slice(&b.m);
        let low = b.m.iter().position(|v| *v != 0).map_or(0, |i| 64 * (i + 1) + b.m[i].trailing_zeros() as usize);
        shr(&mut y, gap as usize);
        y[0] |= u64::from(gap as usize > low); // what fell off still decides ties
        let subtract = a.neg != b.neg;
        let mut carry = subtract;
        for i in 0..N + 2 {
            let yi = if subtract { !y[i] } else { y[i] };
            let (s, c1) = x[i].overflowing_add(yi);
            let (s, c2) = s.overflowing_add(u64::from(carry));
            x[i] = s;
            carry = c1 || c2;
        }
        let r = normal(a.neg, &mut x, a.exp + 64);
        if r.is_zero() { ZERO } else { r }
    }
    /// Results that should be exact (a root of a square, say) come out a hair off: snap them.
    pub fn snap(self) -> Big {
        if self.is_zero() {
            return self;
        }
        let mut m = self.m;
        let (v, carry) = m[0].overflowing_add(1 << 27);
        m[0] = v & !((1 << 28) - 1);
        let mut c = carry;
        for x in &mut m[1..] {
            let (v, o) = x.overflowing_add(u64::from(c));
            *x = v;
            c = o;
        }
        if c { Big { neg: self.neg, exp: self.exp + 1, m: ONE.m } } else { Big { m, ..self } }
    }
    pub fn sub(self, o: Big) -> Big {
        self.add(o.neg())
    }
    pub fn mul(self, o: Big) -> Big {
        if self.is_zero() || o.is_zero() {
            return Big { neg: self.neg != o.neg, ..ZERO };
        }
        let mut p = [0u64; 2 * N];
        product(&self.m, &o.m, &mut p);
        normal(self.neg != o.neg, &mut p, self.exp + o.exp)
    }
    pub fn sqr(self) -> Big {
        self.mul(self)
    }
    pub fn times(self, n: i64) -> Big {
        self.mul(Big::int(n))
    }
    /// ÷ a small whole number
    pub fn over(self, n: u64) -> Big {
        if self.is_zero() {
            return self;
        }
        let mut q = [0u64; N + 1];
        let mut rem = 0u128;
        for i in (0..=N).rev() {
            let cur = rem << 64 | u128::from(if i > 0 { self.m[i - 1] } else { 0 });
            q[i] = (cur / u128::from(n)) as u64;
            rem = cur % u128::from(n);
        }
        normal(self.neg, &mut q, self.exp)
    }
    /// The significand as a double in [0.5, 1).
    fn lead(&self) -> f64 {
        (self.m[N - 1] >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn recip(self) -> Big {
        let d = Big { neg: false, exp: 0, ..self };
        let mut y = Big::from_f64(1.0 / d.lead());
        for _ in 0..3 {
            y = y.add(y.mul(ONE.sub(d.mul(y))));
        }
        Big { neg: self.neg, exp: y.exp - self.exp, ..y }
    }
    pub fn div(self, o: Big) -> Big {
        self.mul(o.recip())
    }
    pub fn sqrt(self) -> Big {
        if self.is_zero() {
            return self;
        }
        // An even exponent, so that only the significand needs a root.
        let half = self.exp.div_euclid(2);
        let d = Big { neg: false, exp: self.exp - 2 * half, ..self };
        // 1/sqrt(d), starting from a straight line and doubling the correct bits.
        let f = d.lead() * if d.exp == 1 { 2.0 } else { 1.0 };
        let mut g = 1.65 - 0.65 * f.min(1.4);
        for _ in 0..7 {
            g *= 1.5 - 0.5 * f * g * g;
        }
        let mut y = Big::from_f64(g);
        for _ in 0..3 {
            y = y.add(y.mul(ONE.sub(d.mul(y.sqr()))).scale(-1));
        }
        let s = d.mul(y);
        // One more step on the root itself.
        let s = s.add(y.mul(d.sub(s.sqr())).scale(-1));
        s.scale(half)
    }
    pub fn from_f64(x: f64) -> Big {
        let b = x.to_bits();
        let e = (b >> 52 & 0x7ff) as i64;
        let m = u128::from(b & ((1 << 52) - 1)) | u128::from(e != 0) << 52;
        Big::new(b >> 63 != 0, m, e.max(1) - 1075)
    }
    /// The nearest whole number, halves away from zero; it must be below 2^62.
    pub fn nearest(self) -> i64 {
        if self.exp < 0 {
            return 0;
        }
        let v = (self.m[N - 1] >> 1 >> (62 - self.exp)) as i64;
        let v = (v + 1) >> 1;
        if self.neg { -v } else { v }
    }
    /// The magnitude in units of 2^last, and whether that is exact. `up`: always away from zero,
    /// always towards it, or (None) to nearest, halves to even. The result must fit.
    pub fn cut(&self, last: i64, up: Option<bool>) -> (u128, bool) {
        let keep = self.exp - last;
        if keep < 0 {
            return (u128::from(up == Some(true)), false);
        }
        let mut a = self.m;
        shr(&mut a, 64 * N - keep.max(1) as usize);
        let v = if keep == 0 { 0 } else { u128::from(a[1]) << 64 | u128::from(a[0]) };
        let mut rest = self.m;
        shl(&mut rest, keep as usize);
        let half = rest[N - 1] >> 63 == 1;
        let more = rest[N - 1] << 1 != 0 || rest[..N - 1].iter().any(|x| *x != 0);
        let away = match up {
            None => half && (more || v & 1 == 1),
            Some(u) => u && (half || more),
        };
        (v + u128::from(away), !half && !more)
    }
    /// Round to `bits` significant bits, halves to even, but no bit below 2^low. Returns the
    /// integer and the exponent of its last bit.
    pub fn round(&self, bits: i64, low: i64) -> (u128, i64) {
        if self.is_zero() {
            return (0, low);
        }
        let last = (self.exp - bits).max(low);
        let keep = self.exp - last;
        if keep < 0 {
            return (0, low);
        }
        let mut a = self.m;
        shr(&mut a, 64 * N - keep.max(1) as usize);
        let v = if keep == 0 { 0 } else { u128::from(a[1]) << 64 | u128::from(a[0]) };
        let mut rest = self.m;
        shl(&mut rest, keep as usize);
        let half = rest[N - 1] >> 63 == 1;
        let more = rest[N - 1] << 1 != 0 || rest[..N - 1].iter().any(|x| *x != 0);
        (v + u128::from(half && (more || v & 1 == 1)), last)
    }
}

/// Limbs from the most significant down, comparable.
trait CollectCmp {
    fn collect_cmp(self) -> [u64; N];
}
impl<'a, I: Iterator<Item = &'a u64>> CollectCmp for I {
    fn collect_cmp(self) -> [u64; N] {
        let mut r = [0; N];
        for (x, y) in r.iter_mut().zip(self) {
            *x = *y;
        }
        r
    }
}

fn product(a: &[u64], b: &[u64], p: &mut [u64]) {
    p.fill(0);
    for (i, x) in a.iter().enumerate() {
        let mut c = 0u128;
        for (j, y) in b.iter().enumerate() {
            c += u128::from(p[i + j]) + u128::from(*x) * u128::from(*y);
            p[i + j] = c as u64;
            c >>= 64;
        }
        p[i + b.len()] = c as u64;
    }
}

/// first + first × ratio(1) + first × ratio(1) × ratio(2) + ... until the terms do not matter.
fn series(first: Big, mut next: impl FnMut(Big, u64) -> Big) -> Big {
    let (mut sum, mut term, mut n) = (first, first, 1);
    loop {
        term = next(term, n);
        if term.is_zero() || term.exp < sum.exp - 64 * N as i64 {
            return sum;
        }
        sum = sum.add(term);
        n += 1;
    }
}

pub fn exp(x: Big) -> Big {
    if x.exp > 40 {
        return if x.neg { ZERO } else { ONE.scale(1 << 41) };
    }
    let k = x.div(LN2).nearest();
    let r = x.sub(LN2.times(k)).scale(-10);
    let mut y = series(r, |t, n| t.mul(r).over(n + 1)); // e^r - 1, which squaring keeps precise
    for _ in 0..10 {
        y = y.scale(1).add(y.sqr());
    }
    y.add(ONE).scale(k)
}
pub fn expm1(x: Big) -> Big {
    if x.is_zero() {
        return x;
    }
    if x.exp < -1 { series(x, |t, n| t.mul(x).over(n + 1)) } else { exp(x).sub(ONE) }
}
pub fn log(x: Big) -> Big {
    // x = m × 2^k with m near 1; a first guess from 2 atanh((m-1)/(m+1)).
    let (mut m, mut k) = (Big { exp: 0, ..x }, x.exp);
    if m.lead() < 0.70710678 {
        m = m.scale(1);
        k -= 1;
    }
    let f = if m.exp == 1 { 2.0 * m.lead() } else { m.lead() };
    let t = (f - 1.0) / (f + 1.0);
    let mut guess = 0.0;
    for i in (0..14).rev() {
        guess = guess * t * t + 1.0 / f64::from(2 * i + 1);
    }
    let mut y = Big::from_f64(2.0 * t * guess);
    // Halley's method triples the correct bits.
    for _ in 0..2 {
        let e = exp(y);
        y = y.add(m.sub(e).scale(1).div(m.add(e)));
    }
    y.add(LN2.times(k))
}
pub fn log1p(x: Big) -> Big {
    if x.is_zero() {
        return x;
    }
    if x.exp < -40 {
        let mut p = x;
        return series(x, |_, n| {
            p = p.mul(x).neg();
            p.over(n + 1)
        });
    }
    log(x.add(ONE))
}

/// x = quarter × π/2 + r with |r| <= π/4; returns r and quarter mod 4.
pub fn reduce(x: Big) -> (Big, i64) {
    if x.exp < 0 {
        return (x, 0);
    }
    // Words of 2/π whose product with x is a multiple of 4 are skipped; 13 more are enough.
    const K: usize = 13;
    let s = ((x.exp - 322).max(0) / 64) as usize;
    let mut w = [0u64; K];
    for (i, y) in w.iter_mut().rev().enumerate() {
        *y = TWO_OVER_PI.get(s + i).copied().unwrap_or(0);
    }
    let mut p = [0u64; N + K];
    product(&x.m, &w, &mut p);
    // p has this many bits after the point.
    let frac = (64 * (s + K) + 64 * N) as i64 - x.exp;
    let frac = frac as usize;
    let mut whole = p;
    shr(&mut whole, frac);
    let mut q = (whole[0] & 3) as i64;
    let top = p.len() * 64 - frac;
    shl(&mut p, top); // the fraction, at the top
    let mut neg = false;
    if p[N + K - 1] >> 63 == 1 {
        q += 1;
        neg = true;
        let mut carry = true;
        for y in &mut p {
            let (v, c) = (!*y).overflowing_add(u64::from(carry));
            *y = v;
            carry = c;
        }
    }
    let r = normal(neg, &mut p, 0).mul(PI).scale(-1);
    if x.neg { (r.neg(), -q & 3) } else { (r, q & 3) }
}
/// sin and cos of a small number.
fn small_sin(r: Big) -> Big {
    if r.is_zero() {
        return r;
    }
    let r2 = r.sqr().neg();
    series(r, |t, n| t.mul(r2).over(2 * n * (2 * n + 1)))
}
fn small_cos(r: Big) -> Big {
    let r2 = r.sqr().neg();
    series(ONE, |t, n| t.mul(r2).over((2 * n - 1) * 2 * n))
}
pub fn sin(x: Big) -> Big {
    let (r, q) = reduce(x);
    let y = if q & 1 == 0 { small_sin(r) } else { small_cos(r) };
    if q & 2 == 0 { y } else { y.neg() }
}
pub fn cos(x: Big) -> Big {
    let (r, q) = reduce(x);
    let y = if q & 1 == 0 { small_cos(r) } else { small_sin(r) };
    if q == 1 || q == 2 { y.neg() } else { y }
}
pub fn tan(x: Big) -> Big {
    let (r, q) = reduce(x);
    let (s, c) = (small_sin(r), small_cos(r));
    if q & 1 == 0 { s.div(c) } else { c.div(s).neg() }
}
pub fn atan(x: Big) -> Big {
    if x.is_zero() {
        return x;
    }
    if x.exp == 1 && x.m == ONE.m {
        return Big { neg: x.neg, ..PI.scale(-2) };
    }
    if x.exp > 0 {
        // |x| > 1
        let y = PI.scale(-1).sub(atan(x.abs().recip()));
        return if x.neg { y.neg() } else { y };
    }
    // Halve the angle until the series is short.
    let (mut t, mut n) = (x, 0);
    while t.exp > -8 {
        t = t.div(ONE.add(ONE.add(t.sqr()).sqrt()));
        n += 1;
    }
    let t2 = t.sqr().neg();
    let mut p = t;
    series(t, |_, k| {
        p = p.mul(t2);
        p.over(2 * k + 1)
    })
    .scale(n)
}
pub fn atan2(y: Big, x: Big) -> Big {
    if x.is_zero() {
        let h = PI.scale(-1);
        return if y.neg { h.neg() } else { h };
    }
    let a = atan(y.div(x).abs());
    let a = if x.neg { PI.sub(a) } else { a };
    if y.neg { a.neg() } else { a }
}
pub fn asin(x: Big) -> Big {
    // (1-x)(1+x) keeps the digits near 1.
    let c = ONE.sub(x).mul(ONE.add(x));
    if c.is_zero() {
        return Big { neg: x.neg, ..PI.scale(-1) };
    }
    atan(x.div(c.sqrt()))
}
pub fn acos(x: Big) -> Big {
    let s = ONE.sub(x).mul(ONE.add(x));
    if s.is_zero() { if x.neg { PI } else { ZERO } } else { atan2(s.sqrt(), x) }
}
pub fn sinh(x: Big) -> Big {
    if x.is_zero() {
        return x;
    }
    if x.exp < -40 {
        let x2 = x.sqr();
        return series(x, |t, n| t.mul(x2).over(2 * n * (2 * n + 1)));
    }
    let e = expm1(x.abs());
    Big { neg: x.neg, ..e.add(e.div(e.add(ONE))).scale(-1) }
}
pub fn cosh(x: Big) -> Big {
    let e = exp(x.abs());
    e.add(e.recip()).scale(-1)
}
pub fn tanh(x: Big) -> Big {
    if x.exp > 10 {
        return Big { neg: x.neg, ..ONE }.sub(Big { neg: x.neg, ..ONE.scale(-300) });
    }
    if x.is_zero() {
        return x;
    }
    let e = expm1(x.abs().scale(1));
    Big { neg: x.neg, ..e.div(e.add(ONE.scale(1))) }
}
pub fn asinh(x: Big) -> Big {
    // log1p(a + a²/(1 + sqrt(1 + a²)))
    let a = x.abs();
    let y = log1p(a.add(a.sqr().div(ONE.add(ONE.add(a.sqr()).sqrt()))));
    Big { neg: x.neg, ..y }
}
pub fn acosh(x: Big) -> Big {
    let t = x.sub(ONE);
    log1p(t.add(t.mul(x.add(ONE)).sqrt()))
}
pub fn atanh(x: Big) -> Big {
    let a = x.abs();
    let y = log1p(a.scale(1).div(ONE.sub(a))).scale(-1);
    Big { neg: x.neg, ..y }
}
pub fn exp2(x: Big) -> Big {
    exp(x.mul(LN2))
}
pub fn exp10(x: Big) -> Big {
    exp(x.mul(log(Big::int(10))))
}
pub fn log2(x: Big) -> Big {
    // The power of two apart, so that whole results are exact.
    let m = Big { exp: 1, ..x };
    log(m).div(LN2).add(Big::int(x.exp - 1))
}
pub fn log10(x: Big) -> Big {
    log(x).div(log(Big::int(10)))
}
/// x^y for x > 0
pub fn pow(x: Big, y: Big) -> Big {
    exp(y.mul(log(x)))
}
pub fn cbrt(x: Big) -> Big {
    if x.is_zero() { x } else { Big { neg: x.neg, ..exp(log(x.abs()).over(3)) } }
}
pub fn hypot(x: Big, y: Big) -> Big {
    x.sqr().add(y.sqr()).sqrt()
}

pub fn erf(x: Big) -> Big {
    if x.is_zero() {
        return x;
    }
    let a = x.abs();
    let y = if a.exp > 4 { ONE.sub(erfc(a)) } else { erf_series(a) };
    Big { neg: x.neg, ..y }
}
/// 2x/√π e^(-x²) Σ (2x²)^n / (1·3·5···(2n+1)): every term is positive, so no digits cancel.
fn erf_series(a: Big) -> Big {
    let x2 = a.sqr();
    let d = x2.scale(1);
    series(a.scale(1), |t, n| t.mul(d).over(2 * n + 1)).mul(exp(x2.neg())).div(PI.sqrt())
}
pub fn erfc(x: Big) -> Big {
    if x.neg || x.less(Big::from_f64(10.5)) {
        return ONE.sub(if x.neg { erf(x) } else { erf_series(x) });
    }
    // Asymptotic: e^(-x²)/(x√π) (1 - 1/(2x²) + 1·3/(2x²)² - ...), up to its smallest term.
    let d = x.sqr().scale(1).recip().neg();
    let (mut sum, mut term) = (ONE, ONE);
    for n in 1.. {
        let next = term.mul(d).times(2 * n - 1);
        if next.exp >= term.exp && n > 1 && !next.abs().less(term.abs()) || next.exp < -320 {
            break;
        }
        sum = sum.add(next);
        term = next;
    }
    exp(x.sqr().neg()).mul(sum).div(x.mul(PI.sqrt()))
}

/// sin(πx)
pub fn sin_pi(x: Big) -> Big {
    let n = x.nearest();
    let s = small_or_not(x.sub(Big::int(n)).mul(PI));
    if n & 1 == 0 { s } else { s.neg() }
}
fn small_or_not(r: Big) -> Big {
    sin(r)
}
/// log Γ(x) for x > 0
pub fn lgamma(x: Big) -> Big {
    let (mut x, mut p) = (x, ONE);
    while x.less(Big::int(40)) {
        p = p.mul(x);
        x = x.add(ONE);
    }
    let i = x.recip();
    let i2 = i.sqr();
    let mut s = ZERO;
    for c in STIRLING.iter().rev() {
        s = s.mul(i2).add(*c);
    }
    let half = ONE.scale(-1);
    x.sub(half).mul(log(x)).sub(x).add(log(PI.scale(1)).scale(-1)).add(s.mul(i)).sub(log(p))
}
/// Γ(x), where x is not 0, -1, -2, ...
pub fn gamma(x: Big) -> Big {
    let half = ONE.scale(-1);
    if x.less(half) {
        return PI.div(sin_pi(x).mul(exp(lgamma(ONE.sub(x)))));
    }
    exp(lgamma(x))
}
/// log |Γ(x)| and whether Γ(x) is negative, where x is not 0, -1, -2, ...
pub fn log_abs_gamma(x: Big) -> (Big, bool) {
    if !x.neg {
        return (lgamma(x), false);
    }
    let s = sin_pi(x);
    (log(PI.div(s.abs())).sub(lgamma(ONE.sub(x))), s.neg)
}

/// (x/2)^n / n! Σ (-x²/4)^k / (k! (n+1)···(n+k))
fn bessel_series(n: i64, x: Big) -> Big {
    let h = x.scale(-1);
    let first = if n < 64 {
        (1..=n).fold(ONE, |t, k| t.mul(h).over(k as u64))
    } else {
        exp(log(h).times(n).sub(lgamma(Big::int(n + 1))))
    };
    let q = h.sqr().neg();
    series(first, |t, k| t.mul(q).over(k).over(n as u64 + k))
}
/// J(n, x) and Y(n, x) for n = 0 or 1 and a large x, by Hankel's expansion.
fn hankel(n: i64, x: Big) -> (Big, Big) {
    let (mut p, mut q, mut term) = (ONE, ZERO, ONE);
    let step = x.scale(3).recip();
    for k in 1i64.. {
        let next = term.times(4 * n * n - (2 * k - 1) * (2 * k - 1)).over(k as u64).mul(step);
        if next.is_zero() || next.exp < -320 || k > 4 && !next.abs().less(term.abs()) {
            break;
        }
        term = next;
        let signed = if (k / 2) & 1 == 1 { term.neg() } else { term };
        if k & 1 == 0 {
            p = p.add(signed);
        } else {
            q = q.add(signed);
        }
    }
    let (s, c) = (sin(x), cos(x));
    let (mut cx, mut sx) = (c.add(s), s.sub(c)); // √2 cos and sin of x - π/4
    if n == 1 {
        (cx, sx) = (sx, cx.neg());
    }
    let f = PI.mul(x).recip().sqrt();
    (f.mul(p.mul(cx).sub(q.mul(sx))), f.mul(p.mul(sx).add(q.mul(cx))))
}
const FAR: i64 = 60;
/// J(n, x) for n >= 0, x > 0
pub fn bessel_j(n: i64, x: Big) -> Big {
    let far = !x.less(Big::int(FAR));
    if !far || x.sqr().less(Big::int(4 * FAR).times(n + 1)) {
        return bessel_series(n, x);
    }
    if n < 2 {
        return hankel(n, x).0;
    }
    let i = x.recip().scale(1);
    if Big::int(n).less(x) {
        let (mut a, mut b) = (hankel(0, x).0, hankel(1, x).0);
        for k in 1..n {
            (a, b) = (b, b.mul(i).times(k).sub(a));
        }
        return b;
    }
    // Downwards from far above n, then scaled so that J0 + 2 J2 + 2 J4 + ... = 1.
    let start = n + 200 + 20 * Big::int(n).sqrt().nearest();
    let (mut above, mut here, mut sum, mut found) = (ZERO, ONE, ZERO, ZERO);
    for k in (1..=start).rev() {
        if k == n {
            found = here;
        }
        if k & 1 == 0 {
            sum = sum.add(here.scale(1));
        }
        (above, here) = (here, here.mul(i).times(k).sub(above));
    }
    found.div(sum.add(here))
}
/// Y(n, x) for n >= 0, x > 0
pub fn bessel_y(n: i64, x: Big) -> Big {
    let (mut a, mut b);
    if x.less(Big::int(FAR)) {
        let (h, two_pi) = (x.scale(-1), PI.recip().scale(1));
        let l = log(h);
        let q = h.sqr().neg();
        // Y0: Σ -H(k) (-x²/4)^k / k!²   Y1: Σ (ψ(k+1) + ψ(k+2)) (-x²/4)^k (x/2) / (k! (k+1)!)
        let (mut harmonic, mut t0, mut t1) = (ZERO, ONE, h);
        let (mut s0, mut s1) = (ZERO, h.mul(ONE.sub(EULER.scale(1))));
        for k in 1u64.. {
            harmonic = harmonic.add(ONE.over(k));
            t0 = t0.mul(q).over(k).over(k);
            t1 = t1.mul(q).over(k).over(k + 1);
            if t0.is_zero() || t0.exp < s0.exp - 330 && t1.exp < s1.exp - 330 {
                break;
            }
            s0 = s0.sub(harmonic.mul(t0));
            s1 = s1.add(harmonic.sub(EULER).scale(1).add(ONE.over(k + 1)).mul(t1));
        }
        a = two_pi.mul(l.add(EULER).mul(bessel_series(0, x)).add(s0));
        b = two_pi.mul(l.mul(bessel_series(1, x)).sub(x.recip())).sub(two_pi.scale(-1).mul(s1));
    } else {
        (a, b) = (hankel(0, x).1, hankel(1, x).1);
    }
    if n == 0 {
        return a;
    }
    let i = x.recip().scale(1);
    for k in 1..n {
        (a, b) = (b, b.mul(i).times(k).sub(a));
        if b.exp > 40000 {
            break; // it only grows: -infinity in every format
        }
    }
    b
}
pub fn pi() -> Big {
    PI
}
