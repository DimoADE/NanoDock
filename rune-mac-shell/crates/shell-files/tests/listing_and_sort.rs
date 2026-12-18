//! Stress and correctness tests for Win32 directory listing, 100k natural sort & filtering,
//! recursive search, and folder size calculation.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use shell_files::fs_listing::{
    SearchOptions, build_expanded_tree, calculate_folder_size, filter_entries, is_network_path,
    list_directory, list_directory_async, natural_cmp, search_directory, sort_entries,
    wildcard_match,
};
use shell_files::{CancelToken, FileEntry, FilterSpec, SortColumn, SortOrder, SortSpec};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn natural_sort_and_filter_100k_entries_stress() {
    const COUNT: usize = 100_000;
    let mut entries = Vec::with_capacity(COUNT);

    for i in 0..COUNT {
        // Pseudo-shuffled order so the sorter does real O(N log N) work.
        let n = (i.wrapping_mul(2654435761)) % COUNT;
        let is_dir = n.is_multiple_of(20);
        let name = if is_dir {
            format!("Folder_{n}")
        } else {
            format!("photo_{n}.png")
        };
        entries.push(FileEntry::new(
            PathBuf::from(format!("C:\\virtual\\{name}")),
            name,
            is_dir,
            false,
            if is_dir { None } else { Some((n as u64) * 1024) },
            1_700_000_000 + n as i64,
            1_700_000_000,
            n.is_multiple_of(50),
            false,
            false,
        ));
    }

    let t_sort = Instant::now();
    sort_entries(&mut entries, SortSpec::default());
    let sort_elapsed = t_sort.elapsed();

    // Folders must come first in natural order: Folder_0, Folder_20, Folder_40, ...
    let dir_count = entries.iter().take_while(|e| e.is_dir).count();
    assert_eq!(dir_count, COUNT / 20);
    assert_eq!(entries[0].name, "Folder_0");
    assert_eq!(entries[1].name, "Folder_20");
    assert_eq!(entries[2].name, "Folder_40");
    assert_eq!(entries[5].name, "Folder_100");
    // Files follow in natural order: photo_1.png < photo_2.png < ... < photo_10.png
    assert_eq!(entries[dir_count].name, "photo_1.png");
    assert_eq!(entries[dir_count + 1].name, "photo_2.png");
    assert_eq!(entries[dir_count + 9].name, "photo_10.png");

    // Filter stress on 100k entries (wildcard + size range + hide hidden).
    let filter = FilterSpec {
        query: "photo_10*".to_string(),
        show_hidden: false,
        extension: Some("png".to_string()),
        min_size: Some(10_000),
        max_size: Some(200_000),
    };
    let t_filter = Instant::now();
    let filtered = filter_entries(&entries, &filter);
    let filter_elapsed = t_filter.elapsed();

    assert!(!filtered.is_empty());
    assert!(filtered.iter().all(|e| !e.is_hidden && e.extension == "png"));
    assert!(filtered.iter().all(|e| e.name.starts_with("photo_10")));

    // Descending size sort check.
    let mut size_sorted = filtered.clone();
    sort_entries(
        &mut size_sorted,
        SortSpec {
            column: SortColumn::Size,
            order: SortOrder::Desc,
            folders_first: false,
        },
    );
    for pair in size_sorted.windows(2) {
        assert!(pair[0].size_bytes.unwrap_or(0) >= pair[1].size_bytes.unwrap_or(0));
    }

    eprintln!(
        "[stress 100k] sort={:?}, filter={:?}, matched={}",
        sort_elapsed,
        filter_elapsed,
        filtered.len()
    );
    assert!(
        sort_elapsed.as_secs() < 5,
        "100k natural sort unexpectedly slow: {sort_elapsed:?}"
    );
}

#[test]
fn natural_cmp_and_wildcard_edge_cases() {
    use std::cmp::Ordering;
    assert_eq!(natural_cmp("file2.txt", "file10.txt"), Ordering::Less);
    assert_eq!(natural_cmp("v1.2.10", "v1.2.2"), Ordering::Greater);
    assert_eq!(natural_cmp("Item 01", "Item 1"), Ordering::Greater);
    assert_eq!(natural_cmp("Alpha", "beta"), Ordering::Less);
    assert!(wildcard_match("*.rs", "Main.RS"));
    assert!(wildcard_match("doc_?.md", "doc_a.md"));
    assert!(!wildcard_match("doc_?.md", "doc_ab.md"));
}

#[test]
fn win32_list_search_tree_and_folder_size() {
    let tmp = TempDir::new("win32-list");
    fs::create_dir_all(tmp.path().join("alpha/nested")).unwrap();
    fs::create_dir_all(tmp.path().join("beta")).unwrap();
    fs::write(tmp.path().join("note_2.txt"), b"hello").unwrap();
    fs::write(tmp.path().join("note_10.txt"), b"world!").unwrap();
    fs::write(tmp.path().join("alpha/nested/code.rs"), b"fn main() {}").unwrap();
    fs::write(tmp.path().join("beta/report.md"), b"# Report").unwrap();

    let snap = list_directory(
        tmp.path(),
        SortSpec::default(),
        &FilterSpec::default(),
        7,
        None,
    )
    .expect("list_directory");
    assert_eq!(snap.generation, 7);
    assert!(!snap.is_network_path);
    let names: Vec<&str> = snap.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta", "note_2.txt", "note_10.txt"]);

    // Async listing with generation preservation.
    let rx = list_directory_async(
        tmp.path().to_path_buf(),
        SortSpec::default(),
        FilterSpec::default(),
        42,
        CancelToken::new(),
    );
    let async_snap = rx.recv().unwrap().unwrap();
    assert_eq!(async_snap.generation, 42);
    assert_eq!(async_snap.total_count, 4);

    // Outline expanded tree flattening.
    let alpha_entries = list_directory(
        &tmp.path().join("alpha"),
        SortSpec::default(),
        &FilterSpec::default(),
        8,
        None,
    )
    .unwrap()
    .entries;
    let mut expanded = HashMap::new();
    expanded.insert(tmp.path().join("alpha"), alpha_entries);
    let flattened = build_expanded_tree(&snap.entries, &expanded, 3);
    assert_eq!(flattened[0].name, "alpha");
    assert!(flattened[0].expanded);
    assert_eq!(flattened[1].name, "nested");
    assert_eq!(flattened[1].depth, 1);

    // Recursive search by extension + wildcard.
    let search = search_directory(
        tmp.path(),
        &SearchOptions {
            filter: FilterSpec {
                query: "*.rs".to_string(),
                show_hidden: false,
                extension: Some("rs".to_string()),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
        99,
        &CancelToken::new(),
    )
    .expect("search_directory");
    assert_eq!(search.entries.len(), 1);
    assert_eq!(search.entries[0].name, "code.rs");

    // Folder size calculation.
    let size = calculate_folder_size(tmp.path(), &CancelToken::new()).expect("folder size");
    assert!(!size.cancelled);
    assert_eq!(size.file_count, 4);
    assert_eq!(size.dir_count, 3);
    assert_eq!(size.total_bytes, 5 + 6 + 12 + 8);

    // Network path detection sanity checks.
    assert!(is_network_path(Path::new(r"\\fileserver\share\docs")));
    assert!(is_network_path(Path::new(r"\\?\UNC\fileserver\share")));
    assert!(!is_network_path(tmp.path()));
}
