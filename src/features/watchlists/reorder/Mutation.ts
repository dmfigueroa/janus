import { createServerFn } from "@tanstack/react-start";
import { reorderItemsSchema } from "./Schema";

export const reorderWatchlistItems = createServerFn({ method: "POST" })
  .validator((data) => reorderItemsSchema.parse(data))
  .handler(async ({ data }) => {
    const { reorderItems } = await import("./Mutation.server");
    return reorderItems(data);
  });
