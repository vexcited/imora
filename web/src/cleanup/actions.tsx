import type { JSX } from "@solidjs/web";
import { createSignal } from "solid-js";

import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";
import { assets } from "../viewer/api";
import { chunk, cleanup, type CleanupQueueName, type CommitResult, plural } from "./api";

type Ask = { title: string; text: string; confirm: string };
type Pending = Ask & { resolve: (ok: boolean) => void };

/** a confirmation asked from code, `ask` resolves once the user answered. */
export function createConfirm() {
  const [pending, setPending] = createSignal<Pending>();
  const answer = (ok: boolean) => {
    const current = pending();
    setPending(undefined);
    current?.resolve(ok);
  };
  const ask = (options: Ask) => new Promise<boolean>((resolve) => setPending({ ...options, resolve }));
  const Confirm = (): JSX.Element => (
    <ConfirmDialog
      open={!!pending()}
      title={pending()?.title ?? ""}
      confirm={pending()?.confirm ?? "Confirm"}
      danger
      onConfirm={() => answer(true)}
      onClose={() => answer(false)}
    >
      {pending()?.text}
    </ConfirmDialog>
  );
  return { ask, Confirm };
}

export type Confirmer = (options: Ask) => Promise<boolean>;

/**
 * asks before photos go: always when the trash is off and the delete is permanent, and when some
 * are in a shared space or an external library. throws when the lookup fails, so nothing is trashed
 * unchecked.
 */
export async function confirmTrash(ask: Confirmer, ids: string[], trashEnabled: boolean) {
  if (!ids.length) return true;
  let inSpaces = 0;
  let external = 0;
  for (const assetIds of chunk(ids)) {
    const found = await cleanup.inSpaces(assetIds);
    inSpaces += found.assetIds.length;
    external += found.externalAssetIds.length;
  }
  const externalWarning = external
    ? [
        `${plural(external, "photo is", "photos are")} from an external library. If the server can only read that folder, ${external === 1 ? "it comes" : "they come"} back at the next library scan and no space is freed.`,
      ]
    : [];
  if (!trashEnabled) {
    const sentences = [
      `The trash is turned off on this server, so ${ids.length === 1 ? "this photo is" : `these ${ids.length} photos are`} deleted permanently. This cannot be undone.`,
    ];
    if (inSpaces) {
      sentences.push(
        `${plural(inSpaces, "photo is", "photos are")} also in a shared space and will be removed for space members too.`,
      );
    }
    sentences.push(...externalWarning);
    return ask({ title: "Permanently delete", text: sentences.join(" "), confirm: "Permanently delete" });
  }
  if (!inSpaces && !external) return true;
  const sentences = inSpaces
    ? [
        `${plural(inSpaces, "photo is", "photos are")} also in a shared space. Trashing removes ${inSpaces === 1 ? "it" : "them"} for space members too.`,
      ]
    : [];
  sentences.push(...externalWarning);
  return ask({ title: "Move to trash", text: sentences.join(" "), confirm: "Trash" });
}

/** what a commit removed: an undo for a few seconds, or a plain notice for a permanent delete. */
export function removedToast(removed: string[], trashEnabled: boolean, onRestored?: (ids: string[]) => void) {
  if (!removed.length) return;
  if (!trashEnabled) {
    toast(`Permanently deleted ${plural(removed.length, "asset", "assets")}`);
    return;
  }
  toast(`Trashed ${plural(removed.length, "asset", "assets")}`, 5000, {
    label: "Undo",
    run: () => {
      assets.restore(removed).then(
        () => onRestored?.(removed),
        (error: Error) => toast(`Unable to restore assets: ${error.message}`),
      );
    },
  });
}

export const skippedToast = (count: number) => {
  if (count) {
    toast(`${plural(count, "photo", "photos")} had already changed and ${count === 1 ? "was" : "were"} skipped`);
  }
};

export type CommitOutcome = { trashed: string[]; kept: number; skipped: CommitResult["skipped"]; failed: boolean };

/**
 * one queue decision through `POST /cleanup/commit`, in requests of at most 1,000 ids a list. resolves
 * to undefined when the user cancels or the check fails, then nothing was committed.
 */
export async function commitWithUndo(options: {
  queue: CleanupQueueName;
  trashIds?: string[];
  keepIds?: string[];
  trashEnabled: boolean;
  ask: Confirmer;
  onRemoved: (ids: string[]) => void;
  onRestored: (ids: string[]) => void;
}): Promise<CommitOutcome | undefined> {
  const trashIds = options.trashIds ?? [];
  const keepIds = options.keepIds ?? [];
  try {
    if (!(await confirmTrash(options.ask, trashIds, options.trashEnabled))) return;
  } catch {
    toast("Could not check the photos before trashing. Nothing was changed.");
    return;
  }
  const trashChunks = chunk(trashIds);
  const keepChunks = chunk(keepIds);
  const outcome: CommitOutcome = { trashed: [], kept: 0, skipped: [], failed: false };
  for (let i = 0; i < Math.max(trashChunks.length, keepChunks.length); i++) {
    try {
      const result = await cleanup.commit({
        queue: options.queue,
        ...(trashChunks[i]?.length ? { trashIds: trashChunks[i] } : {}),
        ...(keepChunks[i]?.length ? { keepIds: keepChunks[i] } : {}),
      });
      outcome.trashed.push(...result.trashed);
      outcome.kept += result.kept;
      outcome.skipped.push(...result.skipped);
    } catch (error) {
      outcome.failed = true;
      toast(`${trashIds.length ? "Unable to delete assets" : "Can't apply changes"}: ${(error as Error).message}`);
      break;
    }
  }
  if (outcome.trashed.length) {
    options.onRemoved(outcome.trashed);
    removedToast(outcome.trashed, options.trashEnabled, options.onRestored);
  }
  skippedToast(outcome.skipped.length);
  return outcome;
}

/** a keep decision, the photos never come back to this queue. */
export async function keep(queue: CleanupQueueName, ids: string[], onRemoved: (ids: string[]) => void) {
  try {
    for (const keepIds of chunk(ids)) await cleanup.commit({ queue, keepIds });
    onRemoved(ids);
    return true;
  } catch (error) {
    toast(`Can't apply changes: ${(error as Error).message}`);
    return false;
  }
}
