//! Which games Lichii has in its game list, read from its game-list scan cache.
//!
//! Lichii (github.com/zortos293/Lichii, branch nx2) keeps the result of its game-folder scan in
//! `<cache dir>/game_list/scan.v1` (`src/qt_common/game_list/scan_cache.h`, `GameListScanCache`):
//! a Qt `QDataStream` (`Qt_6_0`, big endian) that starts with the magic `0x4c58474c` and version
//! 6. Each game row carries its `program_id`. Reading it is the only way to know the user's games
//! without decrypting their files: Lichii keeps the list itself only in memory.

use alloc::collections::BTreeSet;

const SCAN_CACHE_MAGIC: u32 = 0x4c58_474c;
const SCAN_CACHE_VERSION: u32 = 6;
/// Relative to Lichii's cache dir (`<data dir>/cache`, or `$XDG_CACHE_HOME/lichii` for a Linux or
/// macOS install that is not portable).
pub const SCAN_CACHE_REL: &str = "game_list/scan.v1";

/// Lichii's `FileSys::BASE_TITLE_ID_MASK`: a game's update (`+0x800`), add-ons (`+0x1000 + n`)
/// and other programs (`+n`) share its base title id.
const BASE_TITLE_ID_MASK: u64 = !0x1FFF;

/// The base title ids of every game row in the scan cache, or `None` when the bytes are not a
/// version 6 cache or end early. Lichii itself discards such a cache, so it would not show those
/// games either.
pub fn installed_base_title_ids(bytes: &[u8]) -> Option<BTreeSet<u64>> {
    let mut r = Reader { bytes, pos: 0 };
    if r.u32()? != SCAN_CACHE_MAGIC || r.u32()? != SCAN_CACHE_VERSION {
        return None;
    }
    let mut ids = BTreeSet::new();
    r.byte_array()?; // context
    r.byte_array()?; // dependencies
    r.byte_array()?; // firmware
    r.repeat(|r| {
        r.u64()?;
        r.byte_array()
    })?; // storage_titles
    r.repeat(|r| source(r, &mut ids))?;
    (r.pos == bytes.len()).then_some(ids)
}

/// Whether `title_id` (16 hex digits, as the Switch title index keys it) is one of the games of
/// `installed` (from [`installed_base_title_ids`]).
pub fn is_installed(installed: &BTreeSet<u64>, title_id: &str) -> bool {
    u64::from_str_radix(title_id, 16).is_ok_and(|id| installed.contains(&(id & BASE_TITLE_ID_MASK)))
}

fn source(r: &mut Reader<'_>, ids: &mut BTreeSet<u64>) -> Option<()> {
    r.string()?; // path
    r.bool()?; // deep_scan
    r.repeat(|r| {
        r.string()?;
        stamp(r)?;
        r.bool()?; // present
        r.repeat(Reader::string)?; // directories
        r.repeat(Reader::string)
    })?; // directories
    r.repeat(|r| {
        r.string()?;
        file(r, ids)
    })?; // files
    r.repeat(|r| row(r, ids))?; // installed_rows
    r.repeat(Reader::string)?; // watch_paths
    r.repeat(Reader::string) // watch_files
}

fn file(r: &mut Reader<'_>, ids: &mut BTreeSet<u64>) -> Option<()> {
    stamp(r)?;
    r.repeat(|r| {
        r.string()?;
        stamp(r)
    })?; // sidecars
    r.bool()?; // rebuild_manual
    r.repeat(slice)?; // tickets
    r.repeat(|r| {
        slice(r)?;
        r.u64()?; // title_id
        r.u32()?; // version
        r.string()?; // version_string
        r.u8()?; // title_type
        r.u8() // content_type
    })?; // manual_entries
    r.repeat(|r| r.u64().map(drop))?; // manual_titles
    r.repeat(|r| row(r, ids)) // rows
}

fn row(r: &mut Reader<'_>, ids: &mut BTreeSet<u64>) -> Option<()> {
    for _ in 0..6 {
        r.string()?; // path, name, file_type, patches, version, missing_key_reason
    }
    r.byte_array()?; // icon
    r.byte_array()?; // configuration
    let program_id = r.u64()?;
    r.u64()?; // size
    for _ in 0..3 {
        r.bool()?; // switch2, loose, can_forward
    }
    if program_id != 0 {
        ids.insert(program_id & BASE_TITLE_ID_MASK);
    }
    Some(())
}

fn stamp(r: &mut Reader<'_>) -> Option<()> {
    r.u64()?;
    r.u64().map(drop)
}

fn slice(r: &mut Reader<'_>) -> Option<()> {
    r.u64()?;
    r.u64()?;
    r.string()
}

/// A `QDataStream` reader for the types the scan cache uses (`Qt_6_0`: 32-bit sizes).
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let out = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }

    fn u8(&mut self) -> Option<()> {
        self.take(1).map(drop)
    }

    fn bool(&mut self) -> Option<()> {
        self.u8()
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    /// `QByteArray` and `QString` both store a byte length (`0xFFFFFFFF` for a null value).
    fn sized(&mut self) -> Option<()> {
        match self.u32()? {
            u32::MAX => Some(()),
            len => self.take(len as usize).map(drop),
        }
    }

    fn byte_array(&mut self) -> Option<()> {
        self.sized()
    }

    fn string(&mut self) -> Option<()> {
        self.sized()
    }

    /// A `QList` or `QMap`: a 32-bit count, then each element (a map's key then value).
    fn repeat(&mut self, mut each: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        let count = self.u32()?;
        // Each element takes at least one byte: a count past the end is a corrupt cache.
        if count as usize > self.bytes.len() - self.pos {
            return None;
        }
        (0..count).try_for_each(|_| each(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// Writes the scan cache the way Lichii's `GameListScanCache::Cache::Save` does.
    #[derive(Default)]
    struct W(Vec<u8>);

    impl W {
        fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        fn u32(&mut self, v: u32) -> &mut Self {
            self.0.extend_from_slice(&v.to_be_bytes());
            self
        }
        fn u64(&mut self, v: u64) -> &mut Self {
            self.0.extend_from_slice(&v.to_be_bytes());
            self
        }
        fn string(&mut self, s: &str) -> &mut Self {
            let utf16: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
            self.u32(utf16.len() as u32);
            self.0.extend_from_slice(&utf16);
            self
        }
        fn bytes(&mut self, b: &[u8]) -> &mut Self {
            self.u32(b.len() as u32);
            self.0.extend_from_slice(b);
            self
        }
        fn null(&mut self) -> &mut Self {
            self.u32(u32::MAX)
        }
        fn stamp(&mut self) -> &mut Self {
            self.u64(1234).u64(5678)
        }
        fn row(&mut self, program_id: u64) -> &mut Self {
            self.string("/games/x.nsp")
                .string("Game")
                .string("NSP")
                .string("Update (v1)");
            self.string("1.0")
                .null()
                .bytes(&[0x89, b'P', b'N', b'G'])
                .null();
            self.u64(program_id).u64(4_000_000_000).u8(0).u8(0).u8(1)
        }
        fn slice(&mut self) -> &mut Self {
            self.u64(0).u64(16).string("abc.tik")
        }
    }

    const CELESTE: u64 = 0x0100_0000_0000_C000;
    const HOLLOW: u64 = 0x0100_0000_0001_0000;
    const NAND_GAME: u64 = 0x0100_0000_0002_0000;

    fn cache(rows: &[u64], installed_rows: &[u64]) -> Vec<u8> {
        let mut w = W::default();
        w.u32(SCAN_CACHE_MAGIC).u32(SCAN_CACHE_VERSION);
        w.bytes(b"ctx").null().bytes(b"fw");
        w.u32(1).u64(0x0100_0000_0000_0801).bytes(b"title"); // storage_titles
        w.u32(1); // sources
        w.string("/games").u8(1);
        w.u32(1).string("/games/sub").stamp().u8(1); // directories
        w.u32(2).string("a").string("b").u32(1).string("x.nsp");
        w.u32(1).string("/games/x.nsp"); // files
        w.stamp().u32(1).string("x.nsp.json").stamp().u8(0);
        w.u32(1).slice(); // tickets
        w.u32(1)
            .slice()
            .u64(CELESTE)
            .u32(65536)
            .string("1.0.1")
            .u8(0x80)
            .u8(1);
        w.u32(1).u64(CELESTE);
        w.u32(rows.len() as u32);
        for id in rows {
            w.row(*id);
        }
        w.u32(installed_rows.len() as u32);
        for id in installed_rows {
            w.row(*id);
        }
        w.u32(1).string("/games").u32(0);
        w.0
    }

    #[test]
    fn reads_every_game_row_of_every_source() {
        let ids = installed_base_title_ids(&cache(&[CELESTE, HOLLOW, 0], &[NAND_GAME])).unwrap();
        assert_eq!(ids, BTreeSet::from([CELESTE, HOLLOW, NAND_GAME]));
    }

    #[test]
    fn a_row_of_an_update_add_on_or_other_program_counts_as_its_game() {
        let rows = [CELESTE + 0x800, HOLLOW + 0x1001, NAND_GAME + 0x1F];
        let ids = installed_base_title_ids(&cache(&rows, &[])).unwrap();
        assert_eq!(ids, BTreeSet::from([CELESTE, HOLLOW, NAND_GAME]));
    }

    #[test]
    fn an_empty_game_list_has_no_games() {
        let mut w = W::default();
        w.u32(SCAN_CACHE_MAGIC)
            .u32(SCAN_CACHE_VERSION)
            .null()
            .null()
            .null()
            .u32(0)
            .u32(0);
        assert_eq!(installed_base_title_ids(&w.0), Some(BTreeSet::new()));
    }

    #[test]
    fn refuses_another_magic_or_version_a_truncated_cache_and_trailing_bytes() {
        let good = cache(&[CELESTE], &[]);
        let mut bad_magic = good.clone();
        bad_magic[0] ^= 1;
        let mut bad_version = good.clone();
        bad_version[7] = 5;
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(installed_base_title_ids(&bad_magic), None);
        assert_eq!(installed_base_title_ids(&bad_version), None);
        assert_eq!(installed_base_title_ids(&good[..good.len() - 1]), None);
        assert_eq!(installed_base_title_ids(&trailing), None);
        assert_eq!(installed_base_title_ids(&[]), None);
    }

    #[test]
    fn refuses_a_count_larger_than_the_rest_of_the_file() {
        let mut w = W::default();
        w.u32(SCAN_CACHE_MAGIC)
            .u32(SCAN_CACHE_VERSION)
            .null()
            .null()
            .null()
            .u32(u32::MAX);
        assert_eq!(installed_base_title_ids(&w.0), None);
    }

    #[test]
    fn a_title_is_installed_when_its_game_is_in_the_game_list() {
        let installed = installed_base_title_ids(&cache(&[CELESTE, HOLLOW + 0x800], &[])).unwrap();
        assert!(is_installed(&installed, "010000000000C000"));
        assert!(is_installed(&installed, "0100000000010000"));
        assert!(!is_installed(&installed, "0100000000020000"));
        assert!(
            !is_installed(&installed, "010000000000E000"),
            "the next game id"
        );
        assert!(!is_installed(&installed, "not hex"));
    }
}
