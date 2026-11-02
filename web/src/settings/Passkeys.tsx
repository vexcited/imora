import { createSignal, For, onSettled, Show } from "solid-js";
import IconFingerprint from "~icons/tabler/fingerprint";
import IconTrash from "~icons/tabler/trash";

import { ApiError } from "../api";
import ConfirmDialog from "../components/ConfirmDialog";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { isCancelled, type Passkey, passkeys, supportsPasskeys } from "../passkeys";
import { account } from "./api";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

const day = (value: string) => new Date(value).toLocaleDateString(void 0, { dateStyle: "medium" });

const label = (passkey: Passkey) => passkey.name ?? "Passkey";

/** immich's passkey list: add one on this device, rename or delete them, while the server allows passkeys. */
export default function PasskeysSection() {
  const [enabled, setEnabled] = createSignal(false);
  const [list, setList] = createSignal<Passkey[]>();
  const [editing, setEditing] = createSignal<Passkey>();
  const [removing, setRemoving] = createSignal<Passkey>();
  const [name, setName] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const load = () => passkeys.list().then(setList, () => setList([]));
  onSettled(() => {
    account.config().then(
      (config) => setEnabled(!!config.passkey?.enabled),
      () => setEnabled(false),
    );
    void load();
  });

  const edit = (passkey: Passkey) => {
    setName(passkey.name ?? "");
    setEditing(passkey);
  };

  const create = async () => {
    setBusy(true);
    try {
      const created = await passkeys.create();
      await load();
      edit(created);
    } catch (error) {
      if (!isCancelled(error)) toast(message(error));
    } finally {
      setBusy(false);
    }
  };

  const rename = async () => {
    const passkey = editing();
    if (!passkey) return;
    try {
      await passkeys.rename(passkey.id, name().trim() || null);
      toast("Passkey saved");
      setEditing(void 0);
      void load();
    } catch (error) {
      toast(message(error));
    }
  };

  const remove = async () => {
    const passkey = removing();
    if (!passkey) return;
    try {
      await passkeys.remove(passkey.id);
      toast(`Removed passkey: ${label(passkey)}`);
      void load();
    } catch (error) {
      toast(message(error));
    }
    setRemoving(void 0);
  };

  return (
    <Show when={enabled()}>
      <section>
        <div class="flex items-end justify-between px-1 pb-2">
          <h2 class="text-[13px] font-medium muted">Passkeys</h2>
          <Show when={supportsPasskeys()}>
            <button class="btn-quiet" disabled={busy()} onClick={create}>
              New passkey
            </button>
          </Show>
        </div>
        <Show when={list()} fallback={<Spinner />}>
          {(items) => (
            <Show
              when={items().length}
              fallback={
                <div class="surface p-6 text-[14px] muted">
                  No passkeys yet. A passkey signs you in with this device's screen lock, without a password.
                </div>
              }
            >
              <ul class="list-card">
                <For each={items()}>
                  {(passkey) => (
                    <li class="list-row">
                      <span class="tile bg-well muted dark:bg-panel-raised">
                        <IconFingerprint class="size-5" />
                      </span>
                      <div class="min-w-0 flex-1">
                        <p class="truncate font-medium">{label(passkey)}</p>
                        <p class="text-[13px] muted">
                          Created {day(passkey.createdAt)}, last used {passkey.usedAt ? day(passkey.usedAt) : "never"}
                        </p>
                      </div>
                      <button class="btn-quiet" onClick={() => edit(passkey)}>
                        Rename
                      </button>
                      <button
                        class="btn-danger size-9 px-0"
                        aria-label={`Delete ${label(passkey)}`}
                        onClick={() => setRemoving(passkey)}
                      >
                        <IconTrash class="size-4.5" />
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          )}
        </Show>

        <Dialog
          open={!!editing()}
          title="Passkey"
          onClose={() => setEditing(void 0)}
          footer={
            <button class="btn-primary py-2.5" onClick={rename}>
              Save
            </button>
          }
        >
          <label class="flex flex-col gap-1.5">
            <span class="text-[13px] font-medium">Name</span>
            <input class="field" value={name()} onInput={(e) => setName(e.currentTarget.value)} />
          </label>
        </Dialog>

        <ConfirmDialog
          open={!!removing()}
          title="Delete passkey"
          confirm="Delete"
          danger
          onConfirm={remove}
          onClose={() => setRemoving(void 0)}
        >
          Are you sure you want to delete this passkey?
        </ConfirmDialog>
      </section>
    </Show>
  );
}
