import { comicVineIdSchema, providerResourceUrl } from "@/integrations/ProviderIds";
import { parseComicVineResponse } from "@/integrations/comicvine/ParseComicVineResponse.server";
import {
  getComicVineApiKey,
  requestComicVineJson,
} from "@/integrations/comicvine/ComicvineRequest.server";
import { rethrowProviderFailure } from "@/integrations/ProviderRequest.server";
import { z } from "zod";

const comicVineVolumeSchema = z.object({
  name: z.string().nullable().optional(),
});

const comicVineVolumeDetailsResponseSchema = z.object({
  results: comicVineVolumeSchema,
});

const getVolumeDetailsContext = { provider: "comicvine", operation: "get_volume_details" };

async function getComicVolumeDetailsRequest(volumeId: string, signal?: AbortSignal) {
  const apiKey = getComicVineApiKey(getVolumeDetailsContext.operation);
  const url = providerResourceUrl({
    prefix: "https://comicvine.gamespot.com/api/volume/",
    segment: `4050-${volumeId}`,
    searchParams: new URLSearchParams({ api_key: apiKey, format: "json" }),
    trailingSlash: true,
  });
  const rawData = await requestComicVineJson(url, signal, getVolumeDetailsContext);
  const data = parseComicVineResponse(
    comicVineVolumeDetailsResponseSchema,
    rawData,
    getVolumeDetailsContext,
  );

  return { title: data.results.name || "Unknown Title" };
}

export async function getComicVolumeDetails(id: string, signal?: AbortSignal) {
  const volumeId = comicVineIdSchema.parse(id);
  try {
    return await getComicVolumeDetailsRequest(volumeId, signal);
  } catch (error) {
    rethrowProviderFailure(error, "ComicVine API Error", getVolumeDetailsContext);
  }
}
