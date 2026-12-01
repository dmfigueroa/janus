export type MoveItemFailureCode =
  | "not_found"
  | "duplicate"
  | "insertion_choice_required"
  | "no_parent_group"
  | "not_custom_mode"
  | "invalid_reference";

export class MoveItemError extends Error {
  constructor(
    message: string,
    public code: MoveItemFailureCode,
  ) {
    super(message);
    this.name = "MoveItemError";
  }
}
