import {
  buildCustomQueueItems,
  buildFlagshipItems,
  buildLargeCountItems,
  createItem,
  LONG_DESCRIPTION,
} from "./worst-items.mjs";

function singleMovieList(name, description, tmdbId, title, releaseDate, posterPath = null) {
  return {
    name,
    description,
    itemOrderMode: "release",
    items: [createItem({ tmdbId, mediaType: "movie", title, releaseDate, posterPath })],
  };
}

function primaryRotationLists(assetOrigin, images) {
  return [
    {
      name: "Aleksandra Wiśniewska-Kowalczyk’s Complete Criterion & Festival Retrospective — 1927–2026",
      description: LONG_DESCRIPTION,
      itemOrderMode: "release",
      items: buildFlagshipItems(assetOrigin),
    },
    {
      name: "bartholomew.fitzgerald@northwind-industries-holdings.example.com",
      description:
        "Shared custom-order queue for bartholomew.fitzgerald@northwind-industries-holdings.example.com",
      itemOrderMode: "custom",
      items: buildCustomQueueItems(images),
    },
    {
      name: "Đặng Thị Ngọc Hân — Phim Việt Nam & Đông Nam Á",
      description: "4-digit item count and Vietnamese diacritics test.",
      itemOrderMode: "release",
      items: buildLargeCountItems(images.poster),
    },
    {
      name: "نور الهدى عبد الرحمن — قائمة الأفلام والمسلسلات",
      description: "قائمة اختبار للغة العربية والاتجاه من اليمين إلى اليسار.",
      itemOrderMode: "release",
      items: [
        createItem({
          tmdbId: "rtl-1",
          mediaType: "episode",
          parentId: "rtl-p1",
          parentTitle: "نور الهدى عبد الرحمن",
          title: "رحلة عبر الزمن: الحلقة الأولى",
          season: 1,
          episode: "1",
          posterPath: images.episodeOk,
          releaseDate: "2025-05-01",
        }),
      ],
    },
  ];
}

function edgeCaseRotationLists(images) {
  return [
    singleMovieList("J", null, "short-1", "🦊 Fox", "2025-01-15"),
    singleMovieList(
      "<script>alert(1)</script> &amp; **bold**",
      "<b>Not bold</b> &amp; literal entities.",
      "esc-1",
      "  Sam   Lee  — <b>Escaping Check</b>",
      "2025-04-01",
      images.darkLogo,
    ),
    singleMovieList(
      "Weekend Movies",
      "First duplicate-named watchlist.",
      "dup-1",
      "9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f",
      "2025-07-01",
      images.poster,
    ),
    singleMovieList(
      "Weekend Movies",
      "Second duplicate-named watchlist.",
      "dup-2",
      "María José de la Cruz y Fernández",
      "2025-08-01",
      images.poster,
    ),
    singleMovieList(
      "Ólafur Darri Ólafsson · 王秀英の映画リスト",
      "Leading accented capital and CJK without spaces.",
      "cjk-1",
      "王秀英",
      "2024-10-01",
      images.poster,
    ),
    singleMovieList(
      "  Sam   Lee  ",
      "Leading, trailing, and repeated spaces in name.",
      "space-1",
      "dana",
      "2024-02-02",
    ),
  ];
}

function lifecycleWatchlists(poster) {
  return [
    {
      name: "Christopher Alexander Montgomery III — Finished Classics",
      description: "100% completed list.",
      itemOrderMode: "release",
      items: [
        createItem({
          tmdbId: "done-1",
          mediaType: "movie",
          title: "Completed Film One",
          isWatched: true,
          posterPath: poster,
          releaseDate: "1999-03-31",
        }),
        createItem({
          tmdbId: "done-2",
          mediaType: "movie",
          title: "Completed Film Two",
          isWatched: true,
          posterPath: poster,
          releaseDate: "2001-12-19",
        }),
      ],
    },
    {
      name: "Konstantin Oberhauser-Wettstein’s Empty Backlog",
      description: "Zero-item empty watchlist.",
      itemOrderMode: "release",
      items: [],
    },
    {
      ...singleMovieList(
        "Paramètres de confidentialité et de sécurité — Long Paused Title For Detail Header Wrap Test",
        "Paused since Unix epoch.",
        "paused-1",
        "Paused Film",
        "2022-05-05",
        poster,
      ),
      pausedAt: "1970-01-01T00:00:00.000Z",
    },
    {
      ...singleMovieList(
        "Jo",
        "Timezone boundary paused_at date.",
        "paused-2",
        "New Year's Eve Pick",
        "2025-12-31",
        poster,
      ),
      pausedAt: "2025-12-31T23:30:00-08:00",
    },
  ];
}

export function worstDataset(assetOrigin) {
  const images = {
    poster: `${assetOrigin}/__break_ui/img/poster-ok.svg`,
    episodeOk: `${assetOrigin}/__break_ui/img/episode-ok.svg`,
    broken: `${assetOrigin}/__break_ui/img/404.jpg`,
    panorama: `${assetOrigin}/__break_ui/img/panorama.svg`,
    tall: `${assetOrigin}/__break_ui/img/tall.svg`,
    darkLogo: `${assetOrigin}/__break_ui/img/dark-logo.svg`,
  };
  return {
    watchlists: [
      ...primaryRotationLists(assetOrigin, images),
      ...edgeCaseRotationLists(images),
      ...lifecycleWatchlists(images.poster),
    ],
    lineups: [
      {
        name: "Benachrichtigungseinstellungen — Aleksandra Wiśniewska-Kowalczyk’s Weekend Marathon",
        watchlistIndexes: [0, 1, 2, 3, 4, 5, 6, 7],
      },
      { name: "J", watchlistIndexes: [4] },
      { name: "<script>alert(1)</script> &amp; **bold** Lineup", watchlistIndexes: [] },
      { name: "نور الهدى عبد الرحمن — السهرة", watchlistIndexes: [3, 0, 1, 2] },
    ],
  };
}
