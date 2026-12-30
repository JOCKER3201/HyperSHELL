// hyper-shell, no QML counterpart: tests of the QR encoder (docs/SETTINGS.md section 5.9). The expected values come from
// ISO/IEC 18004 and its widely published worked examples: the error correction codewords of "HELLO WORLD" in version
// 1-M (196 35 39 119 235 215 231 226 93 23), the format information strings of level M, the version information of
// versions 7 and 8, the byte capacities of the versions at level M, the layout of the function patterns. The round trip
// reads a made symbol back the way a scanner does (format bits, unmasking, the zigzag, the blocks, the Reed-Solomon
// check, the byte mode header) and compares the text.
//
// Owner: settings-connectivity.

use super::*;

#[test]
fn the_error_correction_of_hello_world_is_the_published_one() {
    // The data codewords of "HELLO WORLD" in version 1-M (alphanumeric mode, as the worked example has it).
    let data = [
        32u8, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17,
    ];
    assert_eq!(
        reed_solomon_remainder(&data, 10),
        [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]
    );
}

#[test]
fn the_format_information_of_level_m_is_the_tables() {
    let table = [
        0b101010000010010u32,
        0b101000100100101,
        0b101111001111100,
        0b101101101001011,
        0b100010111111001,
        0b100000011001110,
        0b100111110010111,
        0b100101010100000,
    ];
    for (mask, expected) in table.into_iter().enumerate() {
        assert_eq!(format_bits(mask as u8), expected, "mask {mask}");
    }
}

#[test]
fn the_version_information_is_the_tables() {
    assert_eq!(version_bits(7), 0b000111110010010100);
    assert_eq!(version_bits(8), 0b001000010110111100);
}

#[test]
fn the_byte_capacities_of_level_m_are_the_tables() {
    let table = [14usize, 26, 42, 62, 84, 106, 122, 152, 180, 213];
    for (index, expected) in table.into_iter().enumerate() {
        assert_eq!(byte_capacity(index + 1), expected, "version {}", index + 1);
    }
    // The smallest version that holds the text is the one chosen.
    assert_eq!(Qr::encode(&"a".repeat(14)).unwrap().version, 1);
    assert_eq!(Qr::encode(&"a".repeat(15)).unwrap().version, 2);
    assert_eq!(Qr::encode(&"a".repeat(213)).unwrap().version, 10);
    assert_eq!(Qr::encode(&"a".repeat(214)), Err(QrError::TooLong));
}

#[test]
fn the_function_patterns_are_where_the_standard_puts_them() {
    let qr = Qr::encode("WIFI:T:WPA;S:Net;P:password;;").unwrap();
    let size = qr.size();
    assert_eq!(size, 17 + 4 * qr.version);
    for (cx, cy) in [(3, 3), (size - 4, 3), (3, size - 4)] {
        // The finder pattern: a dark 3 × 3 centre, a light ring, a dark ring, a light separator.
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let (x, y) = ((cx as i32 + dx) as usize, (cy as i32 + dy) as usize);
                if x >= size || y >= size {
                    continue;
                }
                let want = matches!(dx.abs().max(dy.abs()), 0 | 1 | 3);
                assert_eq!(qr.is_dark(x, y), want, "finder at {cx},{cy}: {dx},{dy}");
            }
        }
    }
    // The timing patterns alternate between the finders.
    for i in 8..size - 8 {
        assert_eq!(qr.is_dark(6, i), i % 2 == 0, "column 6 row {i}");
        assert_eq!(qr.is_dark(i, 6), i % 2 == 0, "row 6 column {i}");
    }
    // The dark module.
    assert!(qr.is_dark(8, size - 8));
    // Version 2 and up have an alignment pattern at (size-7, size-7): dark centre, light ring, dark ring.
    assert!(qr.version >= 2);
    let c = size - 7;
    assert!(qr.is_dark(c, c) && !qr.is_dark(c + 1, c) && qr.is_dark(c + 2, c + 2));
}

/// Reads a symbol the way a scanner does and returns the byte-mode text.
fn read_back(qr: &Qr) -> String {
    let size = qr.size();
    let dark = |x: usize, y: usize| qr.is_dark(x, y);
    // The two copies of the format bits must agree.
    let mut first = 0u32;
    for i in 0..6 {
        first |= u32::from(dark(8, i)) << i;
    }
    first |= u32::from(dark(8, 7)) << 6;
    first |= u32::from(dark(8, 8)) << 7;
    first |= u32::from(dark(7, 8)) << 8;
    for i in 9..15 {
        first |= u32::from(dark(14 - i, 8)) << i;
    }
    let mut second = 0u32;
    for i in 0..8 {
        second |= u32::from(dark(size - 1 - i, 8)) << i;
    }
    for i in 8..15 {
        second |= u32::from(dark(8, size - 15 + i)) << i;
    }
    assert_eq!(first, second, "the format bits are written twice");
    let mask = (0..8u8)
        .find(|mask| format_bits(*mask) == first)
        .expect("the format bits are a valid one");
    assert_eq!(mask, qr.mask);
    // The function modules, to be skipped.
    let mut reference = Matrix::new(qr.version);
    reference.draw_function_patterns(qr.version);
    // The bits in the zigzag, unmasked.
    let mut bits = Vec::new();
    let mut right = size as i32 - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for vertical in 0..size as i32 {
            for j in 0..2 {
                let x = (right - j) as usize;
                let upward = ((right + 1) & 2) == 0;
                let y = (if upward {
                    size as i32 - 1 - vertical
                } else {
                    vertical
                }) as usize;
                if reference.function[y * size + x] {
                    continue;
                }
                let invert = match mask {
                    0 => (x + y).is_multiple_of(2),
                    1 => y.is_multiple_of(2),
                    2 => x.is_multiple_of(3),
                    3 => (x + y).is_multiple_of(3),
                    4 => (x / 3 + y / 2).is_multiple_of(2),
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3).is_multiple_of(2),
                    _ => ((x + y) % 2 + x * y % 3).is_multiple_of(2),
                };
                bits.push(dark(x, y) ^ invert);
            }
        }
        right -= 2;
    }
    let codewords: Vec<u8> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| {
            chunk
                .iter()
                .fold(0u8, |byte, bit| (byte << 1) | u8::from(*bit))
        })
        .collect();
    // De-interleave and check every block's Reed-Solomon codewords.
    let blocks = BLOCKS[qr.version - 1];
    let ecc_len = ECC_PER_BLOCK[qr.version - 1];
    let raw = raw_data_modules(qr.version) / 8;
    assert_eq!(codewords.len(), raw);
    let (short_blocks, short_len) = (blocks - raw % blocks, raw / blocks);
    let mut data: Vec<Vec<u8>> = vec![Vec::new(); blocks];
    let mut at = 0;
    for i in 0..=(short_len - ecc_len) {
        for (j, block) in data.iter_mut().enumerate() {
            if i < short_len - ecc_len + usize::from(j >= short_blocks) {
                block.push(codewords[at]);
                at += 1;
            }
        }
    }
    for (j, block) in data.iter().enumerate() {
        let ecc: Vec<u8> = (0..ecc_len)
            .map(|i| codewords[at + i * blocks + j])
            .collect();
        assert_eq!(reed_solomon_remainder(block, ecc_len), ecc, "block {j}");
    }
    // The byte mode header and the text.
    let stream: Vec<u8> = data.concat();
    let mut reader = stream
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |i| (byte >> i) & 1 == 1));
    let mut take = |count: usize| {
        (0..count).fold(0usize, |value, _| {
            (value << 1) | usize::from(reader.next().unwrap())
        })
    };
    assert_eq!(take(4), 0b0100, "byte mode");
    let length = take(if qr.version < 10 { 8 } else { 16 });
    let text: Vec<u8> = (0..length).map(|_| take(8) as u8).collect();
    String::from_utf8(text).expect("UTF-8")
}

#[test]
fn a_made_symbol_reads_back_as_the_text_in_every_version() {
    for length in [1usize, 14, 15, 26, 27, 42, 62, 84, 106, 122, 152, 180, 213] {
        let text: String = (0..length)
            .map(|i| char::from(b'!' + (i % 90) as u8))
            .collect();
        let qr = Qr::encode(&text).unwrap();
        assert_eq!(
            read_back(&qr),
            text,
            "{length} bytes, version {}",
            qr.version
        );
    }
    // Text that is not ASCII is its UTF-8 bytes.
    let qr = Qr::encode("WIFI:T:WPA;S:Café ☕;P:pässwörd;;").unwrap();
    assert_eq!(read_back(&qr), "WIFI:T:WPA;S:Café ☕;P:pässwörd;;");
}

#[test]
fn the_wifi_payload_escapes_what_the_format_reserves() {
    assert_eq!(
        wifi_payload("Home", Auth::Wpa, "secret123", false),
        "WIFI:T:WPA;S:Home;P:secret123;;"
    );
    assert_eq!(
        wifi_payload("A;B,C:D\\E\"F", Auth::Sae, "p;w", true),
        r#"WIFI:T:SAE;S:A\;B\,C\:D\\E\"F;P:p\;w;H:true;;"#
    );
    // An open network has no password field, whatever the text given.
    assert_eq!(
        wifi_payload("Free", Auth::Open, "ignored", false),
        "WIFI:T:nopass;S:Free;;"
    );
    assert_eq!(
        wifi_payload("Old", Auth::Wep, "12345", false),
        "WIFI:T:WEP;S:Old;P:12345;;"
    );
}

#[test]
fn the_svg_has_the_quiet_zone_and_one_unit_square_per_dark_module() {
    let qr = Qr::encode("hi").unwrap();
    let svg = qr.to_svg();
    let side = qr.size() + 8;
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(svg.contains(&format!("viewBox=\"0 0 {side} {side}\"")));
    let darks = (0..qr.size())
        .flat_map(|y| (0..qr.size()).map(move |x| (x, y)))
        .filter(|(x, y)| qr.is_dark(*x, *y))
        .count();
    assert_eq!(svg.matches("h1v1h-1z").count(), darks);
    // The first finder pattern's corner module sits after the quiet zone.
    assert!(svg.contains("M4,4h1v1h-1z"));
}
