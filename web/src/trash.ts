/** `N asset(s)`, as gallery's trash toasts count. */
export const assetCount = (count: number) => `${count} ${count === 1 ? "asset" : "assets"}`;

/** gallery's `permanently_delete_assets_prompt`. */
export const deletePrompt = (count: number) =>
  count === 1
    ? "Are you sure you want to permanently delete this asset? This will also remove it from its album(s)."
    : `Are you sure you want to permanently delete these ${count} assets? This will also remove them from their album(s).`;
