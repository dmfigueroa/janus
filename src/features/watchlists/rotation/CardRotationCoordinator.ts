import type { CardRotationInput, CardRotationReceipt } from "./CardRotation";

type Result = { success: false; message: string } | { success: true };
type RotationResult =
  | { success: false; message: string }
  | { success: true; receipt: CardRotationReceipt };
type Notice = { title: string; type: "success" | "error"; undo?: () => void };
type RotationEffects = {
  rotate: (input: CardRotationInput) => Promise<RotationResult>;
  undo: (receipt: CardRotationReceipt) => Promise<Result>;
  refresh: () => Promise<void>;
  notify: (notice: Notice) => void;
};

export const CARD_ROTATION_COOLDOWN_MS = 600;

type CardRotationCoordinatorState = {
  pending: boolean;
  tail: Promise<void>;
  listeners: Set<() => void>;
};

export type CardRotationCoordinator = {
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => boolean;
  perform: (input: CardRotationInput, title: string, effects: RotationEffects) => Promise<void>;
};

export function createCardRotationCoordinator(
  cooldownMs: number = CARD_ROTATION_COOLDOWN_MS,
): CardRotationCoordinator {
  const state: CardRotationCoordinatorState = {
    pending: false,
    tail: Promise.resolve(),
    listeners: new Set(),
  };

  function publish(value: boolean) {
    state.pending = value;
    state.listeners.forEach((listener) => listener());
  }

  function enqueue(operation: () => Promise<void>) {
    const wasPending = state.pending;
    publish(true);
    const work = wasPending ? state.tail.then(operation) : operation();
    state.tail = work.catch(() => {});
    const settled = state.tail;
    void state.tail.then(() => {
      if (state.tail === settled) publish(false);
    });
    return work;
  }

  async function refresh(effects: RotationEffects) {
    try {
      await effects.refresh();
      return true;
    } catch {
      return false;
    }
  }

  function undo(receipt: CardRotationReceipt, effects: RotationEffects) {
    return enqueue(async () => {
      let result: Result;
      try {
        result = await effects.undo(receipt);
      } catch {
        effects.notify({ type: "error", title: "Could not undo. Please try again." });
        return;
      }
      const refreshed = await refresh(effects);
      effects.notify(undoNotice(result, refreshed));
    });
  }

  return {
    subscribe: (listener) => {
      state.listeners.add(listener);
      return () => {
        state.listeners.delete(listener);
      };
    },
    getSnapshot: () => state.pending,
    perform(input, title, effects) {
      if (state.pending) return Promise.resolve();
      return enqueue(async () => {
        try {
          let result: RotationResult;
          try {
            result = await effects.rotate(input);
          } catch {
            effects.notify({
              type: "error",
              title: "Could not update watchlist. Please try again.",
            });
            return;
          }
          const refreshed = await refresh(effects);
          if (!result.success) {
            effects.notify({ type: "error", title: result.message });
            return;
          }
          const receipt = result.receipt;
          effects.notify({
            ...savedNotice(refreshed, title),
            undo: () => {
              void undo(receipt, effects);
            },
          });
        } finally {
          await new Promise<void>((resolve) => setTimeout(resolve, cooldownMs));
        }
      });
    },
  };
}

function savedNotice(refreshed: boolean, title: string): Notice {
  if (!refreshed)
    return { type: "error", title: "Saved, but could not refresh. Please refresh the page." };
  return { type: "success", title };
}

function undoNotice(result: Result, refreshed: boolean): Notice {
  if (!result.success) return { type: "error", title: result.message };
  if (!refreshed)
    return { type: "error", title: "Undone, but could not refresh. Please refresh the page." };
  return { type: "success", title: "Action undone" };
}
