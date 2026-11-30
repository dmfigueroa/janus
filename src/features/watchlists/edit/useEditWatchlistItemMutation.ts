import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { useServerFn } from "@tanstack/react-start";
import type { WatchlistItem } from "@/db/Schema";
import { synchronizeWatchlistCaches } from "@/features/watchlists/Cache";
import { editWatchlistItem } from "./Mutation";

export type EditWatchlistItemValues = {
  title: string;
  releaseDate: string;
  posterPath: string | null;
};

export function useEditWatchlistItemMutation(item: WatchlistItem) {
  const queryClient = useQueryClient();
  const router = useRouter();
  const editWatchlistItemFn = useServerFn(editWatchlistItem);

  return useMutation({
    mutationKey: ["watchlists", "edit-item", item.watchlistId, item.id],
    mutationFn: (values: EditWatchlistItemValues) =>
      editWatchlistItemFn({
        data: {
          watchlistId: item.watchlistId,
          itemId: item.id,
          title: values.title,
          releaseDate: values.releaseDate || null,
          posterPath: values.posterPath,
        },
      }),
    onSuccess: (result) => {
      if (result.success) {
        return synchronizeWatchlistCaches(queryClient, router);
      }
    },
  });
}
