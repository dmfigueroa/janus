import { memo } from "react";
import type { WatchlistItemOrderMode } from "@/features/watchlists/Order";
import { ReorderableTimelineRow } from "./ReorderableTimelineRow";
import { TimelineYearHeading } from "./TimelineYearHeading";
import { WatchedRunDisclosure } from "./WatchedRunDisclosure";
import type { WatchlistTimelineBlock } from "./WatchlistTimeline.model";

type BlockContentProps = {
  block: WatchlistTimelineBlock;
  itemOrderMode: WatchlistItemOrderMode;
  showHandleSlot: boolean;
  showHandle: boolean;
  interactionDisabled: boolean;
  onToggleRun: (runKey: string) => void;
};

export const WatchlistTimelineBlockContent = memo(function WatchlistTimelineBlockContent({
  block,
  itemOrderMode,
  showHandleSlot,
  showHandle,
  interactionDisabled,
  onToggleRun,
}: BlockContentProps) {
  if (block.kind === "year") {
    return <TimelineYearHeading year={block.year} />;
  }

  if (block.kind === "disclosure") {
    return <WatchedRunDisclosureBlock block={block} onToggleRun={onToggleRun} />;
  }

  return (
    <ReorderableTimelineRow
      item={block.item}
      showHandleSlot={showHandleSlot}
      showHandle={showHandle}
      interactionDisabled={interactionDisabled}
      itemOrderMode={itemOrderMode}
    />
  );
});

function WatchedRunDisclosureBlock({
  block,
  onToggleRun,
}: {
  block: Extract<WatchlistTimelineBlock, { kind: "disclosure" }>;
  onToggleRun: (runKey: string) => void;
}) {
  return (
    <WatchedRunDisclosure
      count={block.count}
      expanded={block.expanded}
      onToggle={() => onToggleRun(block.runKey)}
    />
  );
}
