import { comicVineIdSchema, providerResourceUrl } from "@/integrations/ProviderIds";
import { parseComicVineResponse } from "@/integrations/comicvine/ParseComicVineResponse.server";
import {
  getComicVineApiKey,
  requestComicVineJson,
} from "@/integrations/comicvine/ComicvineRequest.server";
import { ComicIssueItemSchema } from "@/integrations/comicvine/ComicvineIssuePages.server";
import {
  mapIssueToComicIssue,
  type ComicIssue,
} from "@/integrations/comicvine/ComicvineIssueMapping.server";
import { rethrowProviderFailure } from "@/integrations/ProviderRequest.server";
import { z } from "zod";

const ComicVineIssueDetailSchema = ComicIssueItemSchema.extend({
  volume: z.object({ id: z.number(), name: z.string().nullable().optional() }),
});

const comicVineIssueDetailResponseSchema = z.object({
  results: ComicVineIssueDetailSchema,
});

export type ComicIssueDetail = ComicIssue & {
  parent: { id: string; title: string | null };
};

const getIssueDetailsContext = { provider: "comicvine", operation: "get_issue_details" };

async function getComicIssueRequest(
  parsedIssueId: string,
  signal?: AbortSignal,
): Promise<ComicIssueDetail> {
  const apiKey = getComicVineApiKey(getIssueDetailsContext.operation);
  const url = providerResourceUrl({
    prefix: "https://comicvine.gamespot.com/api/issue/",
    segment: `4000-${parsedIssueId}`,
    searchParams: new URLSearchParams({ api_key: apiKey, format: "json" }),
    trailingSlash: true,
  });
  const rawData = await requestComicVineJson(url, signal, getIssueDetailsContext);
  const data = parseComicVineResponse(
    comicVineIssueDetailResponseSchema,
    rawData,
    getIssueDetailsContext,
  );

  return {
    ...mapIssueToComicIssue(data.results),
    parent: mapIssueParent(data.results),
  };
}

export async function getComicIssue(
  issueId: string,
  signal?: AbortSignal,
): Promise<ComicIssueDetail> {
  const parsedIssueId = comicVineIdSchema.parse(issueId);
  try {
    return await getComicIssueRequest(parsedIssueId, signal);
  } catch (error) {
    rethrowProviderFailure(error, "ComicVine API Error", getIssueDetailsContext);
  }
}

function mapIssueParent(
  issue: z.infer<typeof ComicVineIssueDetailSchema>,
): ComicIssueDetail["parent"] {
  return {
    id: issue.volume.id.toString(),
    title: issue.volume.name ?? null,
  };
}
