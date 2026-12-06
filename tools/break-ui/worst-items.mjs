export function createItem(fields) {
  return {
    source: "tmdb",
    parentId: null,
    parentTitle: null,
    season: null,
    episode: null,
    posterPath: null,
    releaseDate: null,
    voteAverage: null,
    runtime: null,
    customRank: null,
    isWatched: false,
    authors: null,
    ...fields,
  };
}

export const LONG_DESCRIPTION = [
  "Curated retrospective compiled by Aleksandra Wiśniewska-Kowalczyk and Christopher Alexander Montgomery III for the 2026 international archive marathon.",
  "",
  "Schedule notes and restoration credits: https://example.com/workspaces/criterion-club/projects/2026-retrospective/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved",
  "",
  "Literal syntax check: <script>alert(1)</script> &amp; **bold** should render as plain text without HTML injection or raw entity double-decoding.",
  "",
  "This extended curatorial note intentionally runs past two thousand characters so detail pages can verify whether long pasted descriptions clamp, wrap, or push the sticky filter toolbar and timeline off the initial viewport. Every film, television episode, comic issue, game, and book in this sequence reflects a real catalog submission: hyphenated European surnames, stacked Vietnamese diacritics (Đặng Thị Ngọc Hân), right-to-left Arabic titles (نور الهدى عبد الرحمن), unbreakable German compound nouns (Benachrichtigungseinstellungen), zero-epoch timestamps, broken 404 artwork URLs, 4000x200 panoramic banners, 200x4000 skyscraper posters, and transparent dark logos tested in dark mode. Additional commentary covers 35mm preservation prints, multilingual subtitle conventions, director cuts, archival restoration transfers from 1927 through 2026, festival jury notes, and companion readings for weekend discussions across four regional film societies.",
].join("\n");

const TWELVE_AUTHORS = [
  "Aleksandra Wiśniewska-Kowalczyk",
  "Christopher Alexander Montgomery III",
  "Konstantin Oberhauser-Wettstein",
  "Đặng Thị Ngọc Hân",
  "Seán O'Brien-Ó Súilleabháin",
  "María José de la Cruz y Fernández",
  "Ólafur Darri Ólafsson",
  "王秀英",
  "نور الهدى عبد الرحمن",
  "🦊 Fox",
  "👩🏽‍💻 Priya",
  "bartholomew.fitzgerald@northwind-industries-holdings.example.com",
];

export function buildLargeCountItems(poster) {
  return Array.from({ length: 1024 }, (_, index) =>
    createItem({
      tmdbId: `big-count-${index + 1}`,
      mediaType: "movie",
      title:
        index === 892
          ? "Đặng Thị Ngọc Hân — Tập Tiếp Theo Với Nhiều Dấu Tiếng Việt"
          : `Archive Film ${index + 1}`,
      releaseDate: `${1970 + Math.floor(index / 20)}-06-15`,
      runtime: 112,
      isWatched: index < 892,
      posterPath: index === 892 ? poster : null,
    }),
  );
}

export function buildFlagshipItems(origin) {
  const broken = `${origin}/__break_ui/img/404.jpg`;
  const panorama = `${origin}/__break_ui/img/panorama.svg`;
  const tall = `${origin}/__break_ui/img/tall.svg`;
  const darkLogo = `${origin}/__break_ui/img/dark-logo.svg`;
  const watched2024 = Array.from({ length: 12 }, (_, index) =>
    createItem({
      tmdbId: `flagship-w-${index + 1}`,
      mediaType: "movie",
      title: `2024 Watched Selection #${index + 1}`,
      releaseDate: `2024-0${(index % 9) + 1}-12`,
      runtime: 105,
      isWatched: true,
    }),
  );

  return [
    createItem({
      tmdbId: "flagship-single-watched",
      mediaType: "movie",
      title: "Single Watched Run Entry",
      releaseDate: "2023-03-10",
      runtime: 98,
      isWatched: true,
    }),
    ...watched2024,
    createItem({
      tmdbId: "flagship-ep-1",
      mediaType: "episode",
      parentId: "show-9001",
      parentTitle: "Benachrichtigungseinstellungen: The Complete Unabridged Documentary Anthology",
      title:
        "Q3 Board Deck — FINAL (revised) v12 [approved by legal].pdf <script>alert(1)</script>",
      season: 14,
      episode: "108",
      posterPath: broken,
      releaseDate: "2026-03-15",
      runtime: 1284,
    }),
    createItem({
      tmdbId: "flagship-mov-2",
      mediaType: "movie",
      title: "Đặng Thị Ngọc Hân — Tiếng Việt Stacked Diacritics Retrospective",
      posterPath: panorama,
      releaseDate: "2025-12-31",
      runtime: 60,
    }),
    createItem({
      tmdbId: "flagship-book-3",
      mediaType: "book",
      source: "google_books",
      title:
        "Systems Guide: https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved",
      authors: TWELVE_AUTHORS,
      posterPath: tall,
      releaseDate: "2026-01-04",
    }),
    createItem({
      tmdbId: "flagship-comic-4",
      mediaType: "comic",
      source: "comicvine",
      parentId: "vol-404",
      parentTitle: "نور الهدى عبد الرحمن — RTL Anthology",
      title: "Line one\nLine two — Issue with newline & **bold** &amp; entities",
      episode: "1284",
      posterPath: darkLogo,
      releaseDate: null,
    }),
    createItem({
      tmdbId: "flagship-game-5",
      mediaType: "game",
      source: "rawg",
      title: "J",
      releaseDate: "1970-01-01",
      runtime: 77040,
    }),
    createItem({
      tmdbId: "flagship-anime-6",
      mediaType: "anime",
      title: "🦊 Fox & 👩🏽‍💻 Priya: 王秀英の冒険 (Future Release)",
      season: 1,
      episode: "1",
      releaseDate: "2029-11-20",
      runtime: 24,
    }),
  ];
}

export function buildCustomQueueItems(images) {
  return [
    createItem({
      tmdbId: "cust-1",
      mediaType: "movie",
      title: "Benachrichtigungseinstellungen",
      customRank: 1,
      posterPath: images.panorama,
      releaseDate: "2026-02-01",
      runtime: 132,
    }),
    createItem({
      tmdbId: "cust-2",
      mediaType: "movie",
      title: "IMG_20250914_183022_HDR_portrait_edited_edited.HEIC",
      customRank: 2,
      posterPath: images.broken,
      releaseDate: "2025-09-14",
      runtime: 45,
    }),
    createItem({
      tmdbId: "cust-3",
      mediaType: "book",
      source: "google_books",
      title: "Jo",
      authors: ["Jo"],
      customRank: 3,
      posterPath: images.tall,
      releaseDate: "2024",
    }),
    createItem({
      tmdbId: "cust-4",
      mediaType: "movie",
      title: "  Sam   Lee ",
      customRank: 4,
      posterPath: images.darkLogo,
      releaseDate: "2023-11",
    }),
    createItem({
      tmdbId: "cust-5",
      mediaType: "movie",
      title: "Seán O'Brien-Ó Súilleabháin's Pick",
      customRank: 5,
      isWatched: true,
      posterPath: images.poster,
    }),
  ];
}
