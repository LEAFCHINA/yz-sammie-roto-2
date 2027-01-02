//! Pure-Rust generator for the macOS Classic Carbon Resource Manager `.rsrc`
//! file containing a big-endian `PiPL` (ID `16000`) for `YZSammieRoto2.plugin`.
//!
//! Layout conforms to Apple's Resource Manager specification, BAE's binary
//! parser, and `protocol.md` section 1:
//! - Big-endian 256-byte header, data section, and map section (type `b"PiPL"`).
//! - Big-endian PiPL payload with NO leading 2 reserved bytes.
//! - Non-reversed 4CC codes (`8BIM`, `eFKT`, `kind`, `name`, `catg`, `ma64`,
//!   `eMNA`, `eVER`, `eSVR`, `eGLO`, `eGL2`).
//! - `ma64` entry-point symbol encoded as a Pascal string (NOT a C-string).
//! - `eSVR` encoded as two big-endian `u16` values `(13, 0)`.

pub const DISPLAY_NAME: &str = "YZ Sammie roto 2";
pub const MATCH_NAME: &str = "YZ_SammieRoto2";
pub const CATEGORY: &str = "YZ Tools";
pub const ENTRY_SYMBOL: &str = "EffectMain";

pub const fn pack_ae_version(major: u32, minor: u32, bug: u32, stage: u32, build: u32) -> u32 {
    (major << 19) | (minor << 15) | (bug << 11) | (stage << 9) | build
}

pub const EFFECT_VERSION: u32 = pack_ae_version(0, 1, 1, 3, 1);
pub const SPEC_MAJOR: u16 = 13;
pub const SPEC_MINOR: u16 = 0;

// PF_OutFlag_I_DO_DIALOG (0x20)
// | PF_OutFlag_DISPLAY_ERROR_MESSAGE (0x100)
// | PF_OutFlag_DEEP_COLOR_AWARE (0x0200_0000).
// PF_OutFlag_SEND_DO_DIALOG (0x80) and PF_OutFlag_NON_PARAM_VARY are omitted.
pub const OUT_FLAGS: u32 = 0x0200_0120;

// PF_OutFlag2_SUPPORTS_SMART_RENDER (0x0400)
// | PF_OutFlag2_FLOAT_COLOR_AWARE (0x1000)
// | PF_OutFlag2_I_MIX_GUID_DEPENDENCIES (0x0020_0000)
// | PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA (0x0080_0000).
// PF_OutFlag2_SUPPORTS_THREADED_RENDERING (0x0800_0000) is unset (0).
pub const OUT_FLAGS2: u32 = 0x00A0_1400;

pub const PIPL_RESOURCE_ID: i16 = 16000;

fn push_prop_be(out: &mut Vec<u8>, key: [u8; 4], data: &[u8]) {
    out.extend_from_slice(b"8BIM");
    out.extend_from_slice(&key);
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    let pad = (4 - (data.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);
}

fn pascal(s: &str) -> Vec<u8> {
    assert!(s.len() <= 255, "Pascal string exceeds 255 bytes");
    let mut v = Vec::with_capacity(1 + s.len());
    v.push(s.len() as u8);
    v.extend_from_slice(s.as_bytes());
    v
}

/// Builds the big-endian macOS PiPL resource payload (no 2-byte reserved prefix).
pub fn build_macos_pipl() -> Vec<u8> {
    assert!(MATCH_NAME.len() <= 31, "AE match name must be <= 31 bytes");

    let mut svr = Vec::with_capacity(4);
    svr.extend_from_slice(&SPEC_MAJOR.to_be_bytes());
    svr.extend_from_slice(&SPEC_MINOR.to_be_bytes());

    let props: [([u8; 4], Vec<u8>); 9] = [
        (*b"kind", b"eFKT".to_vec()),
        (*b"name", pascal(DISPLAY_NAME)),
        (*b"catg", pascal(CATEGORY)),
        (*b"ma64", pascal(ENTRY_SYMBOL)),
        (*b"eMNA", pascal(MATCH_NAME)),
        (*b"eVER", EFFECT_VERSION.to_be_bytes().to_vec()),
        (*b"eSVR", svr),
        (*b"eGLO", OUT_FLAGS.to_be_bytes().to_vec()),
        (*b"eGL2", OUT_FLAGS2.to_be_bytes().to_vec()),
    ];

    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(&0u32.to_be_bytes()); // PiPL version = 0
    out.extend_from_slice(&(props.len() as u32).to_be_bytes());
    for (key, data) in props {
        push_prop_be(&mut out, key, &data);
    }
    out
}

/// Wraps the big-endian `PiPL` payload in a Classic Carbon Resource Manager `.rsrc` file.
pub fn build_macos_rsrc() -> Vec<u8> {
    let pipl = build_macos_pipl();

    let mut data_sec = Vec::with_capacity(4 + pipl.len());
    data_sec.extend_from_slice(&(pipl.len() as u32).to_be_bytes());
    data_sec.extend_from_slice(&pipl);

    let data_offset: u32 = 256;
    let map_offset: u32 = data_offset + data_sec.len() as u32;
    let data_len: u32 = data_sec.len() as u32;

    let type_list_offset: u16 = 28;
    let name_list_offset: u16 = 28 + 2 + 8 + 12; // 50
    let map_len: u32 = u32::from(name_list_offset);

    let mut header = Vec::with_capacity(256);
    header.extend_from_slice(&data_offset.to_be_bytes());
    header.extend_from_slice(&map_offset.to_be_bytes());
    header.extend_from_slice(&data_len.to_be_bytes());
    header.extend_from_slice(&map_len.to_be_bytes());
    header.resize(256, 0);

    let mut map_sec = Vec::with_capacity(map_len as usize);
    map_sec.extend_from_slice(&header[0..16]);
    map_sec.extend_from_slice(&0u32.to_be_bytes());
    map_sec.extend_from_slice(&0u16.to_be_bytes());
    map_sec.extend_from_slice(&0u16.to_be_bytes());
    map_sec.extend_from_slice(&type_list_offset.to_be_bytes());
    map_sec.extend_from_slice(&name_list_offset.to_be_bytes());
    // Type list
    map_sec.extend_from_slice(&0u16.to_be_bytes()); // 1 type (count - 1)
    map_sec.extend_from_slice(b"PiPL");
    map_sec.extend_from_slice(&0u16.to_be_bytes()); // 1 resource (count - 1)
    map_sec.extend_from_slice(&10u16.to_be_bytes()); // ref list offset relative to type list
    // Reference list (12 bytes)
    map_sec.extend_from_slice(&PIPL_RESOURCE_ID.to_be_bytes());
    map_sec.extend_from_slice(&0xFFFFu16.to_be_bytes()); // unnamed resource
    map_sec.push(0); // attributes
    map_sec.extend_from_slice(&[0u8, 0u8, 0u8]); // 24-bit offset into data section
    map_sec.extend_from_slice(&0u32.to_be_bytes());
    assert_eq!(map_sec.len(), map_len as usize);

    let mut file = Vec::with_capacity(256 + data_sec.len() + map_sec.len());
    file.extend_from_slice(&header);
    file.extend_from_slice(&data_sec);
    file.extend_from_slice(&map_sec);
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn read_be32(buf: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(buf[at..at + 4].try_into().unwrap())
    }

    fn read_be16(buf: &[u8], at: usize) -> u16 {
        u16::from_be_bytes(buf[at..at + 2].try_into().unwrap())
    }

    fn parse_mac_resources<'a>(file: &'a [u8], ty: &[u8; 4]) -> Vec<(i16, &'a [u8])> {
        let data = read_be32(file, 0) as usize;
        let map = read_be32(file, 4) as usize;
        let data_len = read_be32(file, 8) as usize;
        let map_len = read_be32(file, 12) as usize;
        assert_eq!(data + data_len, map);
        assert_eq!(map + map_len, file.len());

        let types = map + read_be16(file, map + 24) as usize;
        let num_types = read_be16(file, types) as usize + 1;
        let mut out = Vec::new();
        for t in 0..num_types {
            let entry = types + 2 + 8 * t;
            if &file[entry..entry + 4] != ty {
                continue;
            }
            let num_refs = read_be16(file, entry + 4) as usize + 1;
            let refs = types + read_be16(file, entry + 6) as usize;
            for r in 0..num_refs {
                let at = refs + 12 * r;
                let id = read_be16(file, at) as i16;
                let offset = data + (read_be32(file, at + 4) as usize & 0x00ff_ffff);
                let len = read_be32(file, offset) as usize;
                out.push((id, &file[offset + 4..offset + 4 + len]));
            }
        }
        out
    }

    fn parse_be_pipl(bytes: &[u8]) -> BTreeMap<[u8; 4], Vec<u8>> {
        assert_eq!(read_be32(bytes, 0), 0);
        let count = read_be32(bytes, 4) as usize;
        let mut at = 8usize;
        let mut map = BTreeMap::new();
        for _ in 0..count {
            assert_eq!(&bytes[at..at + 4], b"8BIM");
            let key: [u8; 4] = bytes[at + 4..at + 8].try_into().unwrap();
            assert_eq!(read_be32(bytes, at + 8), 0);
            let len = read_be32(bytes, at + 12) as usize;
            let data = bytes[at + 16..at + 16 + len].to_vec();
            let pad = (4 - (len % 4)) % 4;
            at += 16 + len + pad;
            map.insert(key, data);
        }
        assert_eq!(at, bytes.len());
        map
    }

    fn decode_pascal(data: &[u8]) -> &str {
        let len = data[0] as usize;
        assert_eq!(1 + len, data.len());
        std::str::from_utf8(&data[1..1 + len]).unwrap()
    }

    #[test]
    fn roundtrip_carbon_rsrc_and_be_pipl_fields() {
        let rsrc = build_macos_rsrc();
        let resources = parse_mac_resources(&rsrc, b"PiPL");
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].0, 16000);

        let props = parse_be_pipl(resources[0].1);
        assert_eq!(props.len(), 9);
        assert_eq!(
            props.get(b"kind").map(Vec::as_slice),
            Some(b"eFKT".as_slice())
        );
        assert_eq!(decode_pascal(&props[b"name"]), "YZ Sammie roto 2");
        assert_eq!(decode_pascal(&props[b"catg"]), "YZ Tools");
        assert_eq!(decode_pascal(&props[b"eMNA"]), "YZ_SammieRoto2");
        assert_eq!(
            props[b"ma64"],
            [
                10u8, b'E', b'f', b'f', b'e', b'c', b't', b'M', b'a', b'i', b'n'
            ]
        );
        assert!(!props.contains_key(b"8664"));

        assert_eq!(read_be32(&props[b"eVER"], 0), 0x0000_8E01);
        assert_eq!(EFFECT_VERSION, crate::EFFECT_VERSION);
        assert_eq!(read_be16(&props[b"eSVR"], 0), 13);
        assert_eq!(read_be16(&props[b"eSVR"], 2), 0);

        let glo = read_be32(&props[b"eGLO"], 0);
        let gl2 = read_be32(&props[b"eGL2"], 0);
        assert_eq!(glo, 0x0200_0120);
        assert_eq!(gl2, 0x00A0_1400);
        assert_eq!(glo, crate::OUT_FLAGS as u32);
        assert_eq!(gl2, crate::OUT_FLAGS2 as u32);
        assert_ne!(glo & 0x0000_0020, 0, "I_DO_DIALOG must be set");
        assert_eq!(glo & 0x0000_0080, 0, "SEND_DO_DIALOG must be omitted");
        assert_eq!(glo & 0x0000_0002, 0, "NON_PARAM_VARY must be omitted");
        assert_ne!(gl2 & 0x0020_0000, 0, "I_MIX_GUID_DEPENDENCIES must be set");
        assert_ne!(
            gl2 & 0x0080_0000,
            0,
            "SUPPORTS_GET_FLATTENED_SEQUENCE_DATA must be set"
        );
        assert_eq!(
            gl2 & 0x0800_0000,
            0,
            "SUPPORTS_THREADED_RENDERING must be unset"
        );
        assert!(!rsrc.windows(10).any(|w| w == b"com.adobe."));
    }
}
