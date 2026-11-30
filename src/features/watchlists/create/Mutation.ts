import { createServerFn } from "@tanstack/react-start";
import { z } from "zod";

export const createWatchlistSchema = z.object({
  name: z.string().trim().min(1, "Name is required"),
  description: z.string().optional(),
  itemOrderMode: z.enum(["release", "custom"]).optional(),
});

export type CreateWatchlistInput = z.infer<typeof createWatchlistSchema>;

export const createWatchlist = createServerFn({ method: "POST" })
  .validator((data) => createWatchlistSchema.parse(data))
  .handler(async ({ data }) => {
    const { createWatchlistMutation } = await import("./Mutation.server");
    return createWatchlistMutation(data);
  });
