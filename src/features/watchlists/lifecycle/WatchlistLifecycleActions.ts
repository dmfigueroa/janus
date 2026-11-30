import { createServerFn } from "@tanstack/react-start";
import { z } from "zod";

const watchlistIdSchema = z.object({
  watchlistId: z.number().int().positive(),
});

const deleteWatchlistSchema = z.object({
  id: z.number().int().positive(),
});

export type DeleteWatchlistInput = z.infer<typeof deleteWatchlistSchema>;

export const pauseWatchlist = createServerFn({ method: "POST" })
  .validator((data) => watchlistIdSchema.parse(data))
  .handler(async ({ data }) => {
    const { pauseWatchlistMutation } = await import("./WatchlistLifecycle.server");
    return pauseWatchlistMutation(data);
  });

export const resumeWatchlist = createServerFn({ method: "POST" })
  .validator((data) => watchlistIdSchema.parse(data))
  .handler(async ({ data }) => {
    const { resumeWatchlistMutation } = await import("./WatchlistLifecycle.server");
    return resumeWatchlistMutation(data);
  });

export const skipWatchlist = createServerFn({ method: "POST" })
  .validator((data) => watchlistIdSchema.parse(data))
  .handler(async ({ data }) => {
    const { skipWatchlistMutation } = await import("./WatchlistLifecycle.server");
    return skipWatchlistMutation(data);
  });

export const deleteWatchlist = createServerFn({ method: "POST" })
  .validator((data) => deleteWatchlistSchema.parse(data))
  .handler(async ({ data }) => {
    const { deleteWatchlistMutation } = await import("../delete/DeleteWatchlist.server");
    return deleteWatchlistMutation(data);
  });
