use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

const SFNT_TTF: u32 = 0x0001_0000;
const SFNT_OTF_CFF: u32 = 0x4F54_544F; // 'OTTO'
const SFNT_TRUE: u32 = 0x7472_7565; // 'true'
const SFNT_TYP1: u32 = 0x7479_7031; // 'typ1'
const TTC_TAG: u32 = 0x7474_6366; // 'ttcf'

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontFace {
    pub postscript: String,
    pub family: String,
    pub id: String,
    pub style: String,
    pub weight: u16,
    pub stretch: u16,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFontFace {
    #[serde(flatten)]
    pub face: FontFace,
    pub modified_at: u64,
    pub user_installed: bool,
}

const MAC_ROMAN_HIGH: [u16; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1,
    0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7, 0x00E9, 0x00E8,
    0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3,
    0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC,
    0x2020, 0x00B0, 0x00A2, 0x00A3, 0x00A7, 0x2022, 0x00B6, 0x00DF,
    0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211,
    0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8,
    0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB,
    0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153,
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0x00F7, 0x25CA,
    0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1,
    0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x00D3, 0x00D4,
    0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC,
    0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
];

fn read_u16_be(buf: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([buf[off], buf[off + 1]])
}

fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_i32_be(buf: &[u8], off: usize) -> i32 {
    i32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_exact_at(file: &File, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    file.read_exact_at(&mut buf, offset)?;
    Ok(buf)
}

fn width_class_to_stretch(w: u16) -> u16 {
    if (1..=9).contains(&w) {
        w
    } else {
        5
    }
}

fn decode_utf16_be(buf: &[u8]) -> Option<String> {
    if buf.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn decode_mac_roman(buf: &[u8]) -> String {
    let mut out = String::with_capacity(buf.len());
    for &b in buf {
        let code = if b < 0x80 {
            b as u32
        } else {
            MAC_ROMAN_HIGH[(b - 0x80) as usize] as u32
        };
        if let Some(ch) = char::from_u32(code) {
            out.push(ch);
        }
    }
    out
}

fn decode_name_string(buf: &[u8], platform_id: u16, encoding_id: u16) -> Option<String> {
    match platform_id {
        3 | 0 => decode_utf16_be(buf),
        1 if encoding_id == 0 => Some(decode_mac_roman(buf)),
        2 => Some(buf.iter().map(|&b| b as char).collect()),
        _ => None,
    }
}

fn score_name_record(platform_id: u16, encoding_id: u16, language_id: u16) -> u16 {
    if platform_id == 3 && encoding_id == 1 && language_id == 0x0409 {
        0
    } else if platform_id == 3 && encoding_id == 1 {
        10
    } else if platform_id == 3 && encoding_id == 10 {
        20
    } else if platform_id == 0 {
        30
    } else if platform_id == 1 && encoding_id == 0 && language_id == 0 {
        40
    } else if platform_id == 1 && encoding_id == 0 {
        50
    } else {
        100
    }
}

#[derive(Clone, Copy)]
struct TableEntry {
    offset: u32,
    length: u32,
}

fn read_table_directory(file: &File, face_offset: u64) -> Option<HashMap<[u8; 4], TableEntry>> {
    let header = read_exact_at(file, face_offset, 12).ok()?;
    let sfnt_version = read_u32_be(&header, 0);
    if !matches!(sfnt_version, SFNT_TTF | SFNT_OTF_CFF | SFNT_TRUE | SFNT_TYP1) {
        return None;
    }
    let num_tables = read_u16_be(&header, 4) as usize;
    if num_tables == 0 || num_tables > 256 {
        return None;
    }
    let records = read_exact_at(file, face_offset + 12, num_tables * 16).ok()?;
    let mut tables = HashMap::with_capacity(num_tables);
    for i in 0..num_tables {
        let base = i * 16;
        let tag = [
            records[base],
            records[base + 1],
            records[base + 2],
            records[base + 3],
        ];
        let offset = read_u32_be(&records, base + 8);
        let length = read_u32_be(&records, base + 12);
        tables.insert(tag, TableEntry { offset, length });
    }
    Some(tables)
}

fn read_name_table(file: &File, table_offset: u64, table_length: u32) -> HashMap<u16, String> {
    let mut result = HashMap::new();
    if table_length < 6 {
        return result;
    }
    let Ok(header) = read_exact_at(file, table_offset, 6) else {
        return result;
    };
    let count = read_u16_be(&header, 2) as usize;
    let string_offset = read_u16_be(&header, 4) as u64;
    let records_len = count * 12;
    if records_len + 6 > table_length as usize {
        return result;
    }
    let Ok(records) = read_exact_at(file, table_offset + 6, records_len) else {
        return result;
    };

    struct BestRecord {
        score: u16,
        platform_id: u16,
        encoding_id: u16,
        length: u16,
        offset: u16,
    }

    let mut best: HashMap<u16, BestRecord> = HashMap::new();
    for i in 0..count {
        let base = i * 12;
        let platform_id = read_u16_be(&records, base);
        let encoding_id = read_u16_be(&records, base + 2);
        let language_id = read_u16_be(&records, base + 4);
        let name_id = read_u16_be(&records, base + 6);
        let length = read_u16_be(&records, base + 8);
        let offset = read_u16_be(&records, base + 10);

        if !matches!(name_id, 1 | 2 | 4 | 6 | 16 | 17) {
            continue;
        }
        let score = score_name_record(platform_id, encoding_id, language_id);
        let replace = match best.get(&name_id) {
            None => true,
            Some(prev) => score < prev.score,
        };
        if replace {
            best.insert(
                name_id,
                BestRecord {
                    score,
                    platform_id,
                    encoding_id,
                    length,
                    offset,
                },
            );
        }
    }

    for (name_id, rec) in best {
        if rec.length == 0 {
            continue;
        }
        let str_off = table_offset + string_offset + rec.offset as u64;
        if str_off + rec.length as u64 > table_offset + table_length as u64 {
            continue;
        }
        let Ok(str_buf) = read_exact_at(file, str_off, rec.length as usize) else {
            continue;
        };
        if let Some(decoded) = decode_name_string(&str_buf, rec.platform_id, rec.encoding_id) {
            if !decoded.is_empty() {
                result.insert(name_id, decoded);
            }
        }
    }

    result
}

fn parse_face(file: &File, face_offset: u64) -> Option<FontFace> {
    let tables = read_table_directory(file, face_offset)?;
    let name_tbl = tables.get(b"name")?;
    let names = read_name_table(file, name_tbl.offset as u64, name_tbl.length);

    let family = names.get(&16).or_else(|| names.get(&1))?.clone();
    let style = names
        .get(&17)
        .or_else(|| names.get(&2))
        .cloned()
        .unwrap_or_else(|| "Regular".to_string());

    let postscript = names.get(&6).cloned().unwrap_or_else(|| {
        format!("{}-{}", family, style)
            .split_whitespace()
            .collect::<String>()
    });

    let mut weight: u16 = 400;
    let mut stretch: u16 = 5;
    if let Some(os2) = tables.get(b"OS/2") {
        if os2.length >= 8 {
            if let Ok(buf) = read_exact_at(file, os2.offset as u64 + 4, 4) {
                let w = read_u16_be(&buf, 0);
                weight = if w == 0 { 400 } else { w };
                stretch = width_class_to_stretch(read_u16_be(&buf, 2));
            }
        }
    }

    let mut italic = false;
    if let Some(head) = tables.get(b"head") {
        if head.length >= 46 {
            if let Ok(buf) = read_exact_at(file, head.offset as u64 + 44, 2) {
                let mac_style = read_u16_be(&buf, 0);
                italic = (mac_style & 0x02) != 0;
            }
        }
    }
    if !italic {
        if let Some(post) = tables.get(b"post") {
            if post.length >= 8 {
                if let Ok(buf) = read_exact_at(file, post.offset as u64 + 4, 4) {
                    if read_i32_be(&buf, 0) != 0 {
                        italic = true;
                    }
                }
            }
        }
    }

    let id = names
        .get(&16)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| family.trim().to_string());

    Some(FontFace {
        postscript: postscript.trim().to_string(),
        family: family.trim().to_string(),
        id,
        style: style.trim().to_string(),
        weight,
        stretch,
        italic,
    })
}

pub fn parse_font_file(path: &Path) -> Vec<FontFace> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let Ok(sig_buf) = read_exact_at(&file, 0, 4) else {
        return Vec::new();
    };
    let sig = read_u32_be(&sig_buf, 0);
    if sig == TTC_TAG {
        let Ok(header) = read_exact_at(&file, 0, 12) else {
            return Vec::new();
        };
        let num_fonts = read_u32_be(&header, 8) as usize;
        if num_fonts == 0 || num_fonts > 1024 {
            return Vec::new();
        }
        let Ok(offsets) = read_exact_at(&file, 12, num_fonts * 4) else {
            return Vec::new();
        };
        let mut faces = Vec::with_capacity(num_fonts);
        for i in 0..num_fonts {
            let off = read_u32_be(&offsets, i * 4) as u64;
            if let Some(face) = parse_face(&file, off) {
                faces.push(face);
            }
        }
        faces
    } else {
        parse_face(&file, 0).into_iter().collect()
    }
}
