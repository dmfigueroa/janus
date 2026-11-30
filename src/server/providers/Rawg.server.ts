import { rawgIdSchema, providerResourceUrl } from "@/integrations/ProviderIds";
import { logMissingProviderConfiguration } from "@/integrations/ProviderLogging.server";
import {
  ProviderRequestError,
  requestProviderJson,
  parseProviderData,
  rethrowProviderFailure,
} from "@/integrations/ProviderRequest.server";
import { z } from "zod";
import { API_PAGE_SIZE } from "../Constants";
import { type UnifiedMedia } from "@/shared/media/UnifiedMedia";

const RawgGameSchema = z.object({
  id: z.number(),
  name: z.string(),
  background_image: z.string().nullable().optional(),
  released: z.string().nullable().optional(),
  rating: z.number().optional(),
});

const RawgResponseSchema = z.object({
  results: z.array(RawgGameSchema).optional(),
  count: z.number().optional(),
});

type RawgGame = z.infer<typeof RawgGameSchema>;

function getGamePoster(image: string | null | undefined) {
  return image || null;
}

function getGameReleaseDate(released: string | null | undefined) {
  return released || undefined;
}

function mapGame(game: RawgGame): UnifiedMedia & { mediaType: "game" } {
  return {
    id: game.id.toString(),
    mediaType: "game",
    source: "rawg",
    title: game.name,
    poster: getGamePoster(game.background_image),
    year: game.released?.split("-")[0],
    releaseDate: getGameReleaseDate(game.released),
    rating: getGameRating(game.rating),
    overview: undefined,
  };
}

function getGameRating(rating: number | undefined) {
  return rating ? rating * 2 : undefined;
}

function formatGameSearch(data: z.infer<typeof RawgResponseSchema>) {
  return {
    results: (data.results || []).map(mapGame),
    totalResults: data.count || 0,
  };
}

function getRawgApiKey(operation: string) {
  const apiKey = process.env.RAWG_API_KEY;
  if (!apiKey) {
    logMissingProviderConfiguration("rawg", operation);
    throw new ProviderRequestError("provider_not_configured");
  }
  return apiKey;
}

async function searchGamesRequest(query: string, page: number, signal?: AbortSignal) {
  const pageSize = API_PAGE_SIZE;
  const context = { provider: "rawg", operation: "search_games" };
  const apiKey = getRawgApiKey(context.operation);
  const url = new URL("https://api.rawg.io/api/games");
  url.search = new URLSearchParams({
    key: apiKey,
    search: query,
    page: page.toString(),
    page_size: pageSize.toString(),
  }).toString();

  const rawData = await requestProviderJson(url.toString(), { signal }, context);
  const data = parseProviderData(RawgResponseSchema, rawData, context);
  return formatGameSearch(data);
}

async function getGameDetailsRequest(gameId: string, signal?: AbortSignal) {
  const context = { provider: "rawg", operation: "get_game_details" };
  const apiKey = getRawgApiKey(context.operation);
  const url = providerResourceUrl({
    prefix: "https://api.rawg.io/api/games/",
    segment: gameId,
    searchParams: new URLSearchParams({ key: apiKey }),
  });
  const item = await requestProviderJson(url, { signal }, context);
  return mapGame(parseProviderData(RawgGameSchema, item, context));
}

export async function searchGames(
  query: string,
  page: number = 1,
  signal?: AbortSignal,
): Promise<{ results: UnifiedMedia[]; totalResults: number }> {
  try {
    return await searchGamesRequest(query, page, signal);
  } catch (error) {
    rethrowProviderFailure(error, "RAWG API Error", {
      provider: "rawg",
      operation: "search_games",
    });
  }
}

export async function getGameDetails(id: string, signal?: AbortSignal) {
  const gameId = rawgIdSchema.parse(id);
  try {
    return await getGameDetailsRequest(gameId, signal);
  } catch (error) {
    rethrowProviderFailure(error, "RAWG API Error", {
      provider: "rawg",
      operation: "get_game_details",
    });
  }
}
