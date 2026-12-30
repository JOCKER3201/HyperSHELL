// hyper-shell, no QML counterpart: a QR code encoder for the Wi-Fi sharing codes of the Hotspot page and of a saved
// network's details (GNOME Settings' Wi-Fi panel and DMS's NetworkWifiTab show a code another device scans to join). No
// QR crate is in the cargo cache, so this is written from ISO/IEC 18004: byte mode, error correction level M, versions
// 1 to 10 (up to 213 bytes), Reed-Solomon over GF(256) with the polynomial 0x11D, the eight masks with the four penalty
// rules, BCH-protected format and version information. The code is drawn as an SVG that the image item decodes.
//
// The Wi-Fi payload is the format ZXing documents (`WIFI:T:WPA;S:name;P:password;;`, with `\`, `;`, `,`, `:` and `"`
// escaped); it holds the password, so it is made when the user asks to see the code and not kept.
//
// Owner: settings-connectivity.

/// What can go wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrError {
    /// The text does not fit version 10 at level M (213 bytes).
    TooLong,
}

/// The error correction level of the codes made here: M, 15 % of the code can be damaged. (Format bits `00`.)
const ECC_FORMAT_BITS: u32 = 0;

/// Error correction codewords per block of versions 1 to 10 at level M (ISO/IEC 18004 table 9).
const ECC_PER_BLOCK: [usize; 10] = [10, 16, 26, 18, 24, 16, 18, 22, 22, 26];
/// The number of error correction blocks of versions 1 to 10 at level M.
const BLOCKS: [usize; 10] = [1, 1, 1, 2, 2, 4, 4, 4, 5, 5];

/// The highest version this encoder makes.
pub const MAX_VERSION: usize = 10;

fn size_of(version: usize) -> usize {
    17 + 4 * version
}

/// The positions of an alignment pattern's centre row and column (empty for version 1).
fn alignment_positions(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let size = size_of(version);
    let count = version / 7 + 2;
    let step = (version * 4 + count * 2 + 1) / (count * 2 - 2) * 2;
    let mut positions: Vec<usize> = (0..count - 1).map(|i| size - 7 - i * step).collect();
    positions.push(6);
    positions.reverse();
    positions
}

/// The modules of a version that carry data and error correction (all but the function patterns).
fn raw_data_modules(version: usize) -> usize {
    let mut result = (16 * version + 128) * version + 64;
    if version >= 2 {
        let align = version / 7 + 2;
        result -= (25 * align - 10) * align - 55;
        if version >= 7 {
            result -= 36;
        }
    }
    result
}

/// The data codewords a version holds at level M.
pub fn data_codewords(version: usize) -> usize {
    raw_data_modules(version) / 8 - ECC_PER_BLOCK[version - 1] * BLOCKS[version - 1]
}

/// The most bytes a version holds in byte mode at level M.
pub fn byte_capacity(version: usize) -> usize {
    let count_bits = if version < 10 { 8 } else { 16 };
    (data_codewords(version) * 8 - 4 - count_bits) / 8
}

// ---- Reed-Solomon over GF(256), x^8 + x^4 + x^3 + x^2 + 1 ---------------------------------------------------------

fn gf_multiply(x: u8, y: u8) -> u8 {
    let mut z: u32 = 0;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= ((u32::from(y) >> i) & 1) * u32::from(x);
    }
    z as u8
}

/// The generator polynomial of `degree`: the product of (x - 2^i), without the leading 1.
fn generator(degree: usize) -> Vec<u8> {
    let mut result = vec![0u8; degree];
    result[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            result[j] = gf_multiply(result[j], root);
            if j + 1 < degree {
                result[j] ^= result[j + 1];
            }
        }
        root = gf_multiply(root, 2);
    }
    result
}

/// The error correction codewords of `data`.
pub fn reed_solomon_remainder(data: &[u8], degree: usize) -> Vec<u8> {
    let divisor = generator(degree);
    let mut result = vec![0u8; degree];
    for byte in data {
        let factor = byte ^ result.remove(0);
        result.push(0);
        for (r, d) in result.iter_mut().zip(&divisor) {
            *r ^= gf_multiply(*d, factor);
        }
    }
    result
}

// ---- the code words ---------------------------------------------------------------------------------------------

struct BitBuffer(Vec<bool>);

impl BitBuffer {
    fn push(&mut self, value: u32, count: usize) {
        for i in (0..count).rev() {
            self.0.push((value >> i) & 1 == 1);
        }
    }
}

/// The data codewords of `text` in byte mode for `version`: mode, count, bytes, terminator, padding.
fn encode_data(text: &[u8], version: usize) -> Vec<u8> {
    let mut bits = BitBuffer(Vec::new());
    bits.push(0b0100, 4);
    bits.push(text.len() as u32, if version < 10 { 8 } else { 16 });
    for byte in text {
        bits.push(u32::from(*byte), 8);
    }
    let capacity = data_codewords(version) * 8;
    let terminator = (capacity - bits.0.len()).min(4);
    bits.push(0, terminator);
    while !bits.0.len().is_multiple_of(8) {
        bits.0.push(false);
    }
    let mut bytes: Vec<u8> = bits
        .0
        .chunks(8)
        .map(|chunk| {
            chunk
                .iter()
                .fold(0u8, |byte, bit| (byte << 1) | u8::from(*bit))
        })
        .collect();
    let mut pad = 0xEC;
    while bytes.len() < data_codewords(version) {
        bytes.push(pad);
        pad ^= 0xEC ^ 0x11;
    }
    bytes
}

/// The data split into blocks, each followed by its error correction, interleaved as the standard says.
pub fn interleave(data: &[u8], version: usize) -> Vec<u8> {
    let blocks = BLOCKS[version - 1];
    let ecc_len = ECC_PER_BLOCK[version - 1];
    let raw_codewords = raw_data_modules(version) / 8;
    let short_blocks = blocks - raw_codewords % blocks;
    let short_len = raw_codewords / blocks;
    let mut split: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut at = 0;
    for i in 0..blocks {
        let len = short_len - ecc_len + usize::from(i >= short_blocks);
        let block = data[at..at + len].to_vec();
        at += len;
        let ecc = reed_solomon_remainder(&block, ecc_len);
        split.push((block, ecc));
    }
    let mut result = Vec::with_capacity(raw_codewords);
    for i in 0..=(short_len - ecc_len) {
        for (j, (block, _)) in split.iter().enumerate() {
            // The short blocks have no byte at the last position.
            if i < block.len() && (i != short_len - ecc_len || j >= short_blocks) {
                result.push(block[i]);
            }
        }
    }
    for i in 0..ecc_len {
        for (_, ecc) in &split {
            result.push(ecc[i]);
        }
    }
    result
}

// ---- the matrix ---------------------------------------------------------------------------------------------------

/// A QR symbol: dark modules, `size` × `size`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Qr {
    /// The version, 1 to 10.
    pub version: usize,
    /// The mask pattern, 0 to 7.
    pub mask: u8,
    size: usize,
    dark: Vec<bool>,
}

struct Matrix {
    size: usize,
    dark: Vec<bool>,
    function: Vec<bool>,
}

impl Matrix {
    fn new(version: usize) -> Matrix {
        let size = size_of(version);
        Matrix {
            size,
            dark: vec![false; size * size],
            function: vec![false; size * size],
        }
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.size + x] = dark;
        self.function[y * self.size + x] = true;
    }

    fn draw_function_patterns(&mut self, version: usize) {
        let size = self.size;
        for i in 0..size {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    let distance = dx.abs().max(dy.abs());
                    let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                    if (0..size as i32).contains(&x) && (0..size as i32).contains(&y) {
                        self.set(x as usize, y as usize, distance != 2 && distance != 4);
                    }
                }
            }
        }
        let positions = alignment_positions(version);
        let last = positions.len().saturating_sub(1);
        for (i, &cy) in positions.iter().enumerate() {
            for (j, &cx) in positions.iter().enumerate() {
                // Not over a finder pattern.
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let distance = dx.abs().max(dy.abs());
                        self.set(
                            (cx as i32 + dx) as usize,
                            (cy as i32 + dy) as usize,
                            distance != 1,
                        );
                    }
                }
            }
        }
        // The format areas are reserved now and written for the chosen mask.
        self.draw_format(0);
        self.draw_version(version);
    }

    fn draw_format(&mut self, mask: u8) {
        let bits = format_bits(mask);
        let bit = |i: u32| (bits >> i) & 1 == 1;
        let size = self.size;
        for i in 0..6 {
            self.set(8, i, bit(i as u32));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i as u32));
        }
        for i in 0..8 {
            self.set(size - 1 - i, 8, bit(i as u32));
        }
        for i in 8..15 {
            self.set(8, size - 15 + i, bit(i as u32));
        }
        // The dark module.
        self.set(8, size - 8, true);
    }

    fn draw_version(&mut self, version: usize) {
        if version < 7 {
            return;
        }
        let bits = version_bits(version);
        let size = self.size;
        for i in 0..18 {
            let dark = (bits >> i) & 1 == 1;
            let (a, b) = (size - 11 + i % 3, i / 3);
            self.set(a, b, dark);
            self.set(b, a, dark);
        }
    }

    /// Puts the codewords in the zigzag from the bottom right, skipping the function patterns.
    fn draw_codewords(&mut self, codewords: &[u8]) {
        let size = self.size as i32;
        let mut index = 0usize;
        let mut right = size - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vertical in 0..size {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = ((right + 1) & 2) == 0;
                    let y = (if upward {
                        size - 1 - vertical
                    } else {
                        vertical
                    }) as usize;
                    if !self.function[y * self.size + x] && index < codewords.len() * 8 {
                        let bit = (codewords[index >> 3] >> (7 - (index & 7))) & 1 == 1;
                        self.dark[y * self.size + x] = bit;
                        index += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    fn apply_mask(&mut self, mask: u8) {
        for y in 0..self.size {
            for x in 0..self.size {
                if self.function[y * self.size + x] {
                    continue;
                }
                let invert = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                self.dark[y * self.size + x] ^= invert;
            }
        }
    }

    /// The penalty of the four rules (ISO/IEC 18004 section 7.8.3).
    fn penalty(&self) -> u32 {
        let size = self.size;
        let at = |x: usize, y: usize| self.dark[y * size + x];
        let mut total = 0u32;
        // Rule 1: runs of five or more of one colour in a row or column; rule 3: the finder-like pattern.
        for horizontal in [true, false] {
            for a in 0..size {
                let line: Vec<bool> = (0..size)
                    .map(|b| if horizontal { at(b, a) } else { at(a, b) })
                    .collect();
                let mut run = 1;
                for i in 1..size {
                    if line[i] == line[i - 1] {
                        run += 1;
                        if run == 5 {
                            total += 3;
                        } else if run > 5 {
                            total += 1;
                        }
                    } else {
                        run = 1;
                    }
                }
                // 1:1:3:1:1 dark-light with four light modules on either side.
                const PATTERN: [bool; 11] = [
                    true, false, true, true, true, false, true, false, false, false, false,
                ];
                for start in 0..size.saturating_sub(10) {
                    let window = &line[start..start + 11];
                    let forward = window.iter().zip(PATTERN).all(|(a, b)| *a == b);
                    let backward = window.iter().zip(PATTERN.iter().rev()).all(|(a, b)| a == b);
                    if forward {
                        total += 40;
                    }
                    if backward {
                        total += 40;
                    }
                }
            }
        }
        // Rule 2: blocks of one colour, 2 × 2.
        for y in 0..size - 1 {
            for x in 0..size - 1 {
                let colour = at(x, y);
                if colour == at(x + 1, y) && colour == at(x, y + 1) && colour == at(x + 1, y + 1) {
                    total += 3;
                }
            }
        }
        // Rule 4: the balance of dark and light modules.
        let dark = self.dark.iter().filter(|d| **d).count();
        let modules = size * size;
        let mut k = 0u32;
        while dark * 20 < (9 - k as usize) * modules || dark * 20 > (11 + k as usize) * modules {
            k += 1;
        }
        total + k * 10
    }
}

/// The 15 format bits of level M and a mask: the data, its BCH remainder (generator 0x537) and the XOR mask 0x5412.
pub fn format_bits(mask: u8) -> u32 {
    let data = (ECC_FORMAT_BITS << 3) | u32::from(mask);
    let mut remainder = data;
    for _ in 0..10 {
        remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537);
    }
    ((data << 10) | remainder) ^ 0x5412
}

/// The 18 version bits (version 7 and up): the version and its BCH remainder (generator 0x1F25).
pub fn version_bits(version: usize) -> u32 {
    let mut remainder = version as u32;
    for _ in 0..12 {
        remainder = (remainder << 1) ^ ((remainder >> 11) * 0x1F25);
    }
    ((version as u32) << 12) | remainder
}

impl Qr {
    /// Encodes `text` (any bytes, as UTF-8 for text) at level M in the smallest version that holds it.
    pub fn encode(text: &str) -> Result<Qr, QrError> {
        let bytes = text.as_bytes();
        let version = (1..=MAX_VERSION)
            .find(|version| bytes.len() <= byte_capacity(*version))
            .ok_or(QrError::TooLong)?;
        let codewords = interleave(&encode_data(bytes, version), version);
        let mut matrix = Matrix::new(version);
        matrix.draw_function_patterns(version);
        matrix.draw_codewords(&codewords);
        let mut best: Option<(u32, u8, Matrix)> = None;
        for mask in 0..8u8 {
            let mut candidate = Matrix {
                size: matrix.size,
                dark: matrix.dark.clone(),
                function: matrix.function.clone(),
            };
            candidate.apply_mask(mask);
            candidate.draw_format(mask);
            let penalty = candidate.penalty();
            if best.as_ref().is_none_or(|(lowest, _, _)| penalty < *lowest) {
                best = Some((penalty, mask, candidate));
            }
        }
        let (_, mask, matrix) = best.expect("eight masks were tried");
        Ok(Qr {
            version,
            mask,
            size: matrix.size,
            dark: matrix.dark,
        })
    }

    /// The side in modules.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether the module at (`x`, `y`) is dark; light outside the symbol.
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }

    /// The symbol as an SVG document with the quiet zone of four modules the standard asks for, black on white, one path
    /// of unit squares (crisp at any size).
    pub fn to_svg(&self) -> String {
        let border = 4;
        let side = self.size() + 2 * border;
        let mut path = String::new();
        for y in 0..self.size() {
            for x in 0..self.size() {
                if self.is_dark(x, y) {
                    path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
                }
            }
        }
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" \
             shape-rendering=\"crispEdges\"><rect width=\"{side}\" height=\"{side}\" fill=\"#ffffff\"/>\
             <path d=\"{path}\" fill=\"#000000\"/></svg>"
        )
    }
}

// ---- the Wi-Fi payload --------------------------------------------------------------------------------------------

/// How a network is secured in the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    /// No password (`nopass`).
    Open,
    /// WPA, WPA2 and WPA3 transition networks (`WPA`).
    Wpa,
    /// WPA3 Personal (`SAE`).
    Sae,
    /// WEP.
    Wep,
}

/// A field of the payload: `\`, `;`, `,`, `:` and `"` escaped by a backslash.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The text a phone's camera reads as "join this network".
pub fn wifi_payload(ssid: &str, auth: Auth, password: &str, hidden: bool) -> String {
    let kind = match auth {
        Auth::Open => "nopass",
        Auth::Wpa => "WPA",
        Auth::Sae => "SAE",
        Auth::Wep => "WEP",
    };
    let mut payload = format!("WIFI:T:{kind};S:{};", escape(ssid));
    if auth != Auth::Open {
        payload.push_str(&format!("P:{};", escape(password)));
    }
    if hidden {
        payload.push_str("H:true;");
    }
    payload.push(';');
    payload
}

#[cfg(test)]
mod tests;
