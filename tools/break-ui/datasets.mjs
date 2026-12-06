import { createItem } from "./worst-items.mjs";

function demoMovie(tmdbId, title, releaseDate, runtime, posterPath, isWatched = false) {
  return createItem({
    tmdbId,
    mediaType: "movie",
    title,
    releaseDate,
    runtime,
    posterPath,
    isWatched,
  });
}

function demoBook(tmdbId, title, releaseDate, customRank, author, posterPath, isWatched = false) {
  return createItem({
    tmdbId,
    mediaType: "book",
    title,
    releaseDate,
    source: "google_books",
    customRank,
    authors: [author],
    posterPath,
    isWatched,
  });
}

export function demoDataset(assetOrigin) {
  const poster = `${assetOrigin}/__break_ui/img/poster-ok.svg`;
  return {
    watchlists: [
      {
        name: "Marvel Cinematic Universe",
        description: "Every MCU film in release order.",
        itemOrderMode: "release",
        items: [
          demoMovie("tmdb-1726", "Iron Man", "2008-05-02", 126, poster, true),
          demoMovie("tmdb-1724", "The Incredible Hulk", "2008-06-13", 114, poster, true),
          demoMovie("tmdb-24428", "The Avengers", "2012-05-04", 143, poster, true),
          demoMovie("tmdb-284054", "Black Panther", "2018-02-16", 134, poster),
          demoMovie("tmdb-299534", "Avengers: Endgame", "2019-04-26", 181, poster),
          demoMovie("tmdb-822119", "Captain America: Brave New World", "2025-02-14", 118, poster),
        ],
      },
      {
        name: "Star Wars",
        description: "The Skywalker saga and adjacent series.",
        itemOrderMode: "release",
        items: [
          demoMovie("tmdb-11", "Star Wars", "1977-05-25", 121, poster, true),
          demoMovie("tmdb-1891", "The Empire Strikes Back", "1980-05-21", 124, poster, true),
          demoMovie("tmdb-140607", "The Force Awakens", "2015-12-18", 136, poster),
          demoMovie("tmdb-181808", "The Last Jedi", "2017-12-15", 152, poster),
        ],
      },
      {
        name: "Anime & Manga",
        description: "A mixed anime and manga backlog.",
        itemOrderMode: "release",
        items: [
          createItem({
            tmdbId: "tmdb-37854",
            mediaType: "anime",
            title: "One Piece",
            releaseDate: "1999-10-20",
            runtime: 24,
            posterPath: poster,
          }),
          createItem({
            tmdbId: "tmdb-1425",
            mediaType: "anime",
            title: "Fullmetal Alchemist: Brotherhood",
            releaseDate: "2009-04-05",
            runtime: 24,
            isWatched: true,
            posterPath: poster,
          }),
          createItem({
            tmdbId: "manga-1",
            mediaType: "manga",
            title: "Berserk",
            releaseDate: "1989-10-01",
            source: "anilist",
            authors: ["Kentaro Miura"],
            posterPath: poster,
          }),
        ],
      },
      {
        name: "Reading List",
        description: "Books in the order I plan to read them.",
        itemOrderMode: "custom",
        items: [
          demoBook("book-1", "The Name of the Wind", "2007-03-27", 1, "Patrick Rothfuss", poster),
          demoBook("book-2", "The Way of Kings", "2010-08-31", 2, "Brandon Sanderson", poster),
          demoBook("book-3", "Dune", "1965-08-01", 3, "Frank Herbert", poster, true),
          demoBook("book-4", "Project Hail Mary", "2021-05-04", 4, "Andy Weir", poster),
        ],
      },
    ],
    lineups: [{ name: "Weekend Picks", watchlistIndexes: [0, 1, 3] }],
  };
}

export function emptyDataset() {
  return { watchlists: [], lineups: [] };
}

export function oneDataset(assetOrigin) {
  const poster = `${assetOrigin}/__break_ui/img/poster-ok.svg`;
  return {
    watchlists: [
      {
        name: "J",
        description: "Single-item boundary check.",
        itemOrderMode: "release",
        items: [demoMovie("one-1", "Jo", "2025-06-01", 95, poster)],
      },
    ],
    lineups: [{ name: "J", watchlistIndexes: [0] }],
  };
}

export function hugeDataset(assetOrigin) {
  const poster = `${assetOrigin}/__break_ui/img/poster-ok.svg`;
  const bigItems = Array.from({ length: 1284 }, (_, index) => {
    const year = 1960 + Math.floor(index / 20);
    const month = String((index % 12) + 1).padStart(2, "0");
    const day = String((index % 28) + 1).padStart(2, "0");
    return demoMovie(
      `huge-main-${index + 1}`,
      `Festival Archive Entry #${index + 1} — Retrospective Selection`,
      `${year}-${month}-${day}`,
      90 + (index % 65),
      index % 4 === 0 ? poster : null,
      index < 412,
    );
  });

  const extraWatchlists = Array.from({ length: 119 }, (_, index) => ({
    name: `Collection ${index + 2} — Archival Queue`,
    description: "Stress-testing large watchlist grids and pickers.",
    itemOrderMode: index % 5 === 0 ? "custom" : "release",
    pausedAt: index % 17 === 0 ? "2025-09-14T12:00:00.000Z" : null,
    items: Array.from({ length: 11 }, (_, itemIndex) =>
      createItem({
        tmdbId: `huge-${index}-${itemIndex}`,
        mediaType: "movie",
        title: `Entry ${itemIndex + 1} of Collection ${index + 2}`,
        releaseDate: `202${itemIndex % 6}-05-10`,
        runtime: 108,
        customRank: index % 5 === 0 ? itemIndex + 1 : null,
        isWatched: itemIndex < 4,
        posterPath: itemIndex === 4 ? poster : null,
      }),
    ),
  }));

  return {
    watchlists: [
      {
        name: "1,284-Item Master Archive",
        description: "Unpaginated timeline render and scroll performance test.",
        itemOrderMode: "release",
        items: bigItems,
      },
      ...extraWatchlists,
    ],
    lineups: [
      {
        name: "All-Hands Mega Lineup",
        watchlistIndexes: Array.from({ length: 24 }, (_, index) => index),
      },
    ],
  };
}
