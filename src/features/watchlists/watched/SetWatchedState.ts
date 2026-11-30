import { createServerFn } from "@tanstack/react-start";
import { z } from "zod";

export const setWatchedStateSchema = z.object({
  itemId: z.number(),
  isWatched: z.boolean(),
  updateWatchlistRecency: z.boolean().optional(),
});

export type SetWatchedStateInput = z.infer<typeof setWatchedStateSchema>;

export const setWatchedState = createServerFn({ method: "POST" })
  .validator((data) => setWatchedStateSchema.parse(data))
  .handler(async ({ data }) => {
    const { setWatchedStateMutation } = await import("../lifecycle/WatchlistLifecycle.server");
    return setWatchedStateMutation(data);
  });
