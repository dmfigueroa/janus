import { createServerFn } from "@tanstack/react-start";
import { moveItemToWatchlistSchema, moveParentToWatchlistSchema } from "./Schema";

export const moveItemToWatchlist = createServerFn({ method: "POST" })
  .validator((data) => moveItemToWatchlistSchema.parse(data))
  .handler(async ({ data }) => {
    const { moveItemToWatchlistMutation } = await import("./MoveWatchlistItems.server");
    return moveItemToWatchlistMutation(data);
  });

export const moveParentToWatchlist = createServerFn({ method: "POST" })
  .validator((data) => moveParentToWatchlistSchema.parse(data))
  .handler(async ({ data }) => {
    const { moveParentAndChildrenToWatchlistMutation } =
      await import("./MoveWatchlistItems.server");
    return moveParentAndChildrenToWatchlistMutation(data);
  });
