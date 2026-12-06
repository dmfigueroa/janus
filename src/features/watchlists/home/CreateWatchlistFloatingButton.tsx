import { IconButton } from "@chakra-ui/react";
import { Plus } from "lucide-react";
import { WatchlistFormDialog } from "@/features/watchlists/components/WatchlistFormDialog";

export function CreateWatchlistFloatingButton() {
  return (
    <WatchlistFormDialog
      mode="create"
      trigger={
        <IconButton
          aria-label="Create watchlist"
          position="fixed"
          bottom="calc(6rem + env(safe-area-inset-bottom, 0px))"
          right="calc(1.5rem + env(safe-area-inset-right, 0px))"
          zIndex={40}
          display={{ base: "inline-flex", md: "none" }}
          w={14}
          h={14}
          rounded="full"
          colorPalette="pink"
          shadow="lg"
          _active={{ transform: "scale(0.97)" }}
          _motionReduce={{ _active: { transform: "none" } }}
        >
          <Plus size={28} />
        </IconButton>
      }
    />
  );
}
