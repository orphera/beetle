//! Difficulty tables for the song list: reading `tables/` (put there by
//! `bpm table`) and matching them to the songs.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use beetle_core::{
    disc_address, Constraint, CourseChart, CourseDef, DifficultyTable, SongAddress, SongMetadata,
    TableIndex,
};
use beetle_render::strings;

/// Where `bpm table` keeps the tables; the same folder it writes to.
fn tables_dir() -> PathBuf {
    std::env::var("BEETLE_TABLES_DIR").map_or_else(|_| PathBuf::from("tables"), PathBuf::from)
}

/// Every table in `tables/`, ordered by file name (the order they are
/// prioritized in). Files that are not tables are skipped.
pub fn load_tables() -> Vec<DifficultyTable> {
    read_tables(&tables_dir())
}

fn read_tables(dir: &std::path::Path) -> Vec<DifficultyTable> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "tbl"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| DifficultyTable::parse(&fs::read_to_string(path).ok()?))
        .collect()
}

/// The installed tables, matched to `songs`.
pub fn build_index(songs: &[SongMetadata]) -> TableIndex {
    let mut tables = load_tables();
    tables.extend(disc_dan_tables(songs));
    let mut index = TableIndex::new(tables);
    index.match_songs(songs.iter().map(|s| (s.id, s.md5)));
    index
}

/// The courses of the game discs in the library, one course-only table per
/// disc (after the installed tables, in the order the games came out): the
/// dan courses, then each EXPERT course at every style and difficulty its
/// songs all have (the game lets the player pick; here each pick is its own
/// course, with the pick as its `variant`, and the list shows them as one
/// row). A course names its charts by the ids of the library songs read from
/// that disc; a course with a chart the library does not list from that disc
/// is left out.
fn disc_dan_tables(songs: &[SongMetadata]) -> Vec<DifficultyTable> {
    let mut images: Vec<&str> = Vec::new();
    for song in songs {
        if let SongAddress::Disc { image, .. } = SongAddress::parse(&song.file_path) {
            if !images.contains(&image) {
                images.push(image);
            }
        }
    }
    // One index of the library by address for every course chart (a
    // course's charts were found by scanning the whole library each, about
    // 7 s at startup with every disc; B4).
    let by_address: HashMap<&str, &SongMetadata> =
        songs.iter().map(|s| (s.file_path.as_str(), s)).collect();
    let mut tables: Vec<_> = images
        .into_iter()
        .filter_map(|image| disc_dan_table(image, &by_address))
        .collect();
    tables.sort_by_key(|(order, _)| *order);
    tables.into_iter().map(|(_, table)| table).collect()
}

fn disc_dan_table(
    image: &str,
    by_address: &HashMap<&str, &SongMetadata>,
) -> Option<(u32, DifficultyTable)> {
    let mut disc = crate::sources::reader_for(image)?.open(image).ok()?;
    let table = disc.courses()?;
    let chart_of = |key: &String| {
        let found = by_address.get(disc_address(image, key).as_str())?;
        Some(CourseChart {
            md5: Some(found.md5),
            sha256: Some(found.id),
            title: found.title.clone(),
        })
    };
    let courses: Vec<CourseDef> = table
        .courses
        .iter()
        .filter_map(|course| {
            Some(CourseDef {
                name: course.name.clone(),
                charts: course.charts.iter().map(chart_of).collect::<Option<_>>()?,
                // The disc does not say which lane options its dan mode
                // allows; mirror is assumed, as in most dan tables.
                constraints: if course.dan {
                    vec![Constraint::GradeMirror]
                } else {
                    Vec::new()
                },
                trophies: Vec::new(),
                variant: course.variant.clone(),
            })
        })
        .collect();
    if courses.is_empty() {
        return None;
    }
    Some((
        table.order,
        DifficultyTable {
            name: strings::fill(strings::DISC_COURSE_TABLE(), &[&table.game]),
            source: disc_address(image, ""),
            courses,
            ..DifficultyTable::default()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use beetle_core::{ChartId, TableEntry};

    fn table(name: &str) -> DifficultyTable {
        DifficultyTable {
            name: name.into(),
            symbol: "t".into(),
            entries: vec![TableEntry {
                level: "1".into(),
                sha256: Some(ChartId::synthetic(1)),
                ..TableEntry::default()
            }],
            ..DifficultyTable::default()
        }
    }

    #[test]
    fn tables_are_read_in_file_name_order_and_junk_is_skipped() {
        let dir = std::env::temp_dir().join(format!("beetle_tables_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("b.tbl"), table("Second").serialize()).unwrap();
        fs::write(dir.join("a.tbl"), table("First").serialize()).unwrap();
        fs::write(dir.join("c.tbl"), "not a table").unwrap();
        fs::write(dir.join("readme.txt"), "ignored").unwrap();

        let names: Vec<String> = read_tables(&dir).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["First", "Second"]);
        assert!(read_tables(&dir.join("missing")).is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
