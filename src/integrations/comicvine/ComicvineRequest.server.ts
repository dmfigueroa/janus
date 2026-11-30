import { logMissingProviderConfiguration } from "@/integrations/ProviderLogging.server";
import {
  ProviderRequestError,
  requestProviderJson,
  type ProviderRequestContext,
} from "@/integrations/ProviderRequest.server";

export function getComicVineApiKey(operation: string) {
  const apiKey = process.env.COMICVINE_API_KEY;
  if (!apiKey) {
    logMissingProviderConfiguration("comicvine", operation);
    throw new ProviderRequestError("provider_not_configured");
  }
  return apiKey;
}

export function requestComicVineJson(
  url: string | URL,
  signal: AbortSignal | undefined,
  context: ProviderRequestContext,
) {
  return requestProviderJson(url, { headers: { "User-Agent": "JanusApp/1.0" }, signal }, context);
}
