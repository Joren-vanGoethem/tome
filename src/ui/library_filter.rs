//! Pure library filtering, sorting and search.
//! No I/O: file existence and storage state are computed once per library
//! reload and passed in as sets.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::{Book, BookId, Storage};
use crate::timefmt::split_names;

/// The library view switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryView {
    #[default]
    Recent,
    Author,
    Reader,
}

/// Everything the book filter depends on.
#[derive(Debug, Clone, Copy)]
pub struct FilterOptions<'a> {
    pub view: LibraryView,
    /// `None` = "All".
    pub selected: Option<&'a str>,
    pub hide_offline: bool,
    pub swap: bool,
    /// Books that are not playable right now (hide-offline rule).
    pub unavailable: &'a HashSet<BookId>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchResults {
    pub books: Vec<BookId>,
    pub authors: Vec<String>,
    pub readers: Vec<String>,
}

impl SearchResults {
    pub fn is_empty(&self) -> bool {
        self.books.is_empty() && self.authors.is_empty() && self.readers.is_empty()
    }
}

fn shown_with_hide_offline(book: &Book, hide_offline: bool, unavailable: &HashSet<BookId>) -> bool {
    !hide_offline || !unavailable.contains(&book.id)
}

fn matches_view(book: &Book, opts: &FilterOptions<'_>) -> bool {
    let Some(name) = opts.selected else {
        return opts.view != LibraryView::Recent || book.last_played > 0;
    };
    match opts.view {
        LibraryView::Recent => book.last_played > 0,
        LibraryView::Author => book.author_for(opts.swap).contains(name),
        LibraryView::Reader => book.reader_for(opts.swap).contains(name),
    }
}

/// Filter and sort.
pub fn visible_books<'a>(books: &'a [Book], opts: &FilterOptions<'_>) -> Vec<&'a Book> {
    let mut shown: Vec<&Book> = books
        .iter()
        .filter(|b| !b.hidden)
        .filter(|b| shown_with_hide_offline(b, opts.hide_offline, opts.unavailable))
        .filter(|b| matches_view(b, opts))
        .collect();
    if opts.view == LibraryView::Recent {
        shown.sort_by_key(|b| std::cmp::Reverse(b.last_played));
        return shown;
    }
    shown.sort_by_cached_key(|b| b.name.to_lowercase());
    shown
}

fn names_of(book: &Book, view: LibraryView, swap: bool) -> Vec<String> {
    match view {
        LibraryView::Reader => split_names(book.reader_for(swap)),
        LibraryView::Author | LibraryView::Recent => split_names(book.author_for(swap)),
    }
}

/// Split, de-duplicated, sorted names for the Author/Reader sidebar.
pub fn name_list(books: &[Book], view: LibraryView, opts: &FilterOptions<'_>) -> Vec<String> {
    let names: BTreeSet<String> = books
        .iter()
        .filter(|b| !b.hidden)
        .filter(|b| shown_with_hide_offline(b, opts.hide_offline, opts.unavailable))
        .flat_map(|b| names_of(b, view, opts.swap))
        .collect();
    names.into_iter().collect()
}

fn matching_names(pool: &[&Book], view: LibraryView, swap: bool, query: &str) -> Vec<String> {
    let names: BTreeSet<String> = pool
        .iter()
        .flat_map(|b| names_of(b, view, swap))
        .filter(|name| name.to_lowercase().contains(query))
        .collect();
    names.into_iter().collect()
}

/// Case-insensitive substring search. Books removed from
/// the library (hidden) are not offered.
pub fn search(books: &[Book], query: &str, opts: &FilterOptions<'_>) -> SearchResults {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return SearchResults::default();
    }
    let pool: Vec<&Book> = books
        .iter()
        .filter(|b| !b.hidden)
        .filter(|b| shown_with_hide_offline(b, opts.hide_offline, opts.unavailable))
        .collect();
    let mut hits: Vec<&Book> = pool
        .iter()
        .copied()
        .filter(|b| book_matches(b, &query))
        .collect();
    hits.sort_by_cached_key(|b| b.name.to_lowercase());
    SearchResults {
        books: hits.iter().map(|b| b.id).collect(),
        authors: matching_names(&pool, LibraryView::Author, opts.swap, &query),
        readers: matching_names(&pool, LibraryView::Reader, opts.swap, &query),
    }
}

fn book_matches(book: &Book, query: &str) -> bool {
    [&book.name, &book.author, &book.reader]
        .iter()
        .any(|field| field.to_lowercase().contains(query))
}

/// A book is online unless its first chapter lives under an external
/// storage that is not reachable.
pub fn is_online(book: &Book, offline_roots: &[PathBuf]) -> bool {
    let Some(first) = book.chapters.first() else {
        return false;
    };
    !offline_roots
        .iter()
        .any(|root| first.path.starts_with(root))
}

/// External storages whose folder does not exist right now.
pub fn offline_roots(storages: &[Storage], exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    storages
        .iter()
        .filter(|s| s.external && !exists(&s.path))
        .map(|s| s.path.clone())
        .collect()
}

/// Hide-offline rule, inverted: books that are neither (online or
/// downloaded) nor have at least one existing file.
pub fn unavailable_books(
    books: &[Book],
    offline_roots: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
) -> HashSet<BookId> {
    books
        .iter()
        .filter(|b| {
            let reachable = is_online(b, offline_roots) || b.downloaded;
            !reachable || !b.chapters.iter().any(|c| exists(&c.path))
        })
        .map(|b| b.id)
        .collect()
}

/// "Available Offline" is only offered for books on external storage.
pub fn is_on_external_storage(book: &Book, storages: &[Storage]) -> bool {
    let Some(first) = book.chapters.first() else {
        return false;
    };
    storages
        .iter()
        .any(|s| s.external && first.path.starts_with(&s.path))
}

/// Progress fraction of a book while it is loaded in the player, using the
/// live position instead of the last saved one.
pub fn live_fraction(book: &Book, chapter_index: usize, in_chapter: Duration) -> f32 {
    let total = book.duration().as_secs_f64();
    if total < 1.0 || chapter_index >= book.chapters.len() {
        return book.progress_fraction();
    }
    let before: Duration = book.chapters[..chapter_index]
        .iter()
        .map(|c| c.length)
        .sum();
    ((before + in_chapter).as_secs_f64() / total).clamp(0.0, 1.0) as f32
}

/// Wall-clock duration of media time at `speed`.
pub fn by_speed(media: Duration, speed: f32) -> Duration {
    if !speed.is_finite() || speed <= 0.0 {
        return media;
    }
    media.div_f32(speed)
}

/// External-drive guess: folders under the usual removable/network mount points.
pub fn looks_external(path: &Path) -> bool {
    ["/media", "/run/media", "/mnt"]
        .iter()
        .any(|root| path.starts_with(root))
}

/// Groups chapter indices by disc, preserving order.
pub fn chapters_by_disc(book: &Book) -> Vec<(u32, Vec<usize>)> {
    let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
    for (index, chapter) in book.chapters.iter().enumerate() {
        match groups.last_mut() {
            Some((disc, items)) if *disc == chapter.disc => items.push(index),
            _ => groups.push((chapter.disc, vec![index])),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BookPosition, Chapter};

    fn chapter(id: i64, disc: u32, path: &str, secs: u64) -> Chapter {
        Chapter {
            id,
            book_id: 1,
            name: String::new(),
            number: id as u32,
            disc,
            file_id: id,
            path: PathBuf::from(path),
            start: Duration::ZERO,
            length: Duration::from_secs(secs),
            position: Duration::ZERO,
        }
    }

    fn book(id: BookId, name: &str, author: &str, reader: &str, last_played: i64) -> Book {
        Book {
            id,
            name: name.into(),
            author: author.into(),
            reader: reader.into(),
            position: BookPosition::NotStarted,
            speed: 1.0,
            last_played,
            offline: false,
            downloaded: false,
            hidden: false,
            people_edited: false,
            chapters: vec![chapter(id * 10, 1, &format!("/lib/{name}/1.mp3"), 60)],
        }
    }

    fn library() -> Vec<Book> {
        let mut hidden = book(4, "Hidden", "Zed", "Ann", 9);
        hidden.hidden = true;
        vec![
            book(1, "beta", "Ann; Bob", "Carl", 5),
            book(2, "Alpha", "Bob", "Dora & Ann", 0),
            book(3, "gamma", "Carl/Eve", "Bob", 7),
            hidden,
        ]
    }

    fn opts<'a>(
        view: LibraryView,
        selected: Option<&'a str>,
        none: &'a HashSet<BookId>,
    ) -> FilterOptions<'a> {
        FilterOptions {
            view,
            selected,
            hide_offline: false,
            swap: false,
            unavailable: none,
        }
    }

    fn ids(books: &[&Book]) -> Vec<BookId> {
        books.iter().map(|b| b.id).collect()
    }

    #[test]
    fn recent_shows_played_books_newest_first() {
        let books = library();
        let none = HashSet::new();
        let shown = visible_books(&books, &opts(LibraryView::Recent, None, &none));
        assert_eq!(ids(&shown), vec![3, 1]);
    }

    #[test]
    fn author_view_sorts_by_name_case_insensitively_and_filters() {
        let books = library();
        let none = HashSet::new();
        let all = visible_books(&books, &opts(LibraryView::Author, None, &none));
        assert_eq!(ids(&all), vec![2, 1, 3]);
        let bob = visible_books(&books, &opts(LibraryView::Author, Some("Bob"), &none));
        assert_eq!(ids(&bob), vec![2, 1]);
    }

    #[test]
    fn swap_exchanges_author_and_reader() {
        let books = library();
        let none = HashSet::new();
        let mut o = opts(LibraryView::Author, Some("Dora"), &none);
        o.swap = true;
        assert_eq!(ids(&visible_books(&books, &o)), vec![2]);
    }

    #[test]
    fn hide_offline_drops_unavailable_books() {
        let books = library();
        let unavailable: HashSet<BookId> = [1].into_iter().collect();
        let mut o = opts(LibraryView::Author, None, &unavailable);
        o.hide_offline = true;
        assert_eq!(ids(&visible_books(&books, &o)), vec![2, 3]);
        assert!(!name_list(&books, LibraryView::Reader, &o).contains(&"Carl".to_string()));
    }

    #[test]
    fn name_list_splits_dedups_sorts_and_skips_hidden() {
        let books = library();
        let none = HashSet::new();
        let o = opts(LibraryView::Author, None, &none);
        assert_eq!(
            name_list(&books, LibraryView::Author, &o),
            vec!["Ann", "Bob", "Carl", "Eve"]
        );
        assert_eq!(
            name_list(&books, LibraryView::Reader, &o),
            vec!["Ann", "Bob", "Carl", "Dora"]
        );
    }

    #[test]
    fn search_groups_books_and_names() {
        let books = library();
        let none = HashSet::new();
        let o = opts(LibraryView::Recent, None, &none);
        let found = search(&books, "AN", &o);
        assert_eq!(found.books, vec![2, 1]);
        assert_eq!(found.authors, vec!["Ann"]);
        assert_eq!(found.readers, vec!["Ann"]);
        assert!(search(&books, "  ", &o).is_empty());
        assert!(search(&books, "nothing", &o).is_empty());
    }

    #[test]
    fn availability_uses_offline_roots_downloads_and_files() {
        let books = library();
        let storages = vec![Storage {
            id: 1,
            path: "/lib".into(),
            default: true,
            external: true,
        }];
        let roots = offline_roots(&storages, |_| false);
        assert_eq!(roots, vec![PathBuf::from("/lib")]);
        assert!(!is_online(&books[0], &roots));
        let mut downloaded = books[0].clone();
        downloaded.downloaded = true;
        let set = unavailable_books(&[books[0].clone(), downloaded], &roots, |_| true);
        assert_eq!(set.len(), 1);
        assert!(unavailable_books(&books[..1], &[], |_| false).contains(&1));
        assert!(is_on_external_storage(&books[0], &storages));
    }

    #[test]
    fn live_fraction_counts_previous_chapters() {
        let mut b = book(1, "x", "a", "r", 0);
        b.chapters.push(chapter(11, 2, "/lib/x/2.mp3", 60));
        assert_eq!(live_fraction(&b, 1, Duration::from_secs(30)), 0.75);
        assert_eq!(chapters_by_disc(&b), vec![(1, vec![0]), (2, vec![1])]);
    }

    #[test]
    fn by_speed_divides_and_ignores_invalid_speeds() {
        assert_eq!(
            by_speed(Duration::from_secs(60), 2.0),
            Duration::from_secs(30)
        );
        assert_eq!(
            by_speed(Duration::from_secs(60), 0.0),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn external_guess() {
        assert!(looks_external(Path::new("/run/media/me/usb/books")));
        assert!(!looks_external(Path::new("/home/me/Audiobooks")));
    }
}
