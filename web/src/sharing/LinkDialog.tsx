import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconCopy from "~icons/tabler/copy";

import Alert from "../components/Alert";
import Dialog from "../components/Dialog";
import { getServerConfig } from "../queries";
import { linkUrl, type LinkOptions, type SharedLink } from "./api";

const expiries: [string, number | null][] = [
  ["Never", null],
  ["30 minutes", 30 * 60_000],
  ["1 hour", 3_600_000],
  ["6 hours", 6 * 3_600_000],
  ["1 day", 86_400_000],
  ["7 days", 7 * 86_400_000],
  ["30 days", 30 * 86_400_000],
  ["3 months", 90 * 86_400_000],
  ["1 year", 365 * 86_400_000],
];

function Toggle(props: {
  label: string;
  hint: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label class={["flex items-center gap-3 py-2.5", props.disabled ? "opacity-50" : "cursor-pointer"]}>
      <span class="min-w-0 flex-1">
        <span class="block text-[15px] font-medium">{props.label}</span>
        <span class="block text-[13px] muted">{props.hint}</span>
      </span>
      <input
        type="checkbox"
        class="peer sr-only"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(event) => props.onChange(event.currentTarget.checked)}
      />
      <span
        class={[
          "relative h-7 w-12 shrink-0 rounded-full transition peer-focus-visible:(ring-2 ring-amethyst ring-offset-2)",
          props.checked ? "bg-grape dark:bg-wisteria" : "bg-well dark:bg-panel-raised",
        ]}
      >
        <span
          class={[
            "absolute top-0.5 size-6 rounded-full bg-white shadow transition-all",
            props.checked ? "left-5.5" : "left-0.5",
          ]}
        />
      </span>
    </label>
  );
}

/** a copyable link address. */
export function CopyLink(props: { link: SharedLink }) {
  const config = createMemo(() => getServerConfig());
  const [copied, setCopied] = createSignal(false);
  const url = () => linkUrl(props.link, config());

  const copy = async () => {
    await navigator.clipboard.writeText(url());
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  };

  return (
    <div class="flex items-center gap-2 rounded-2xl bg-well py-1.5 pl-4 pr-1.5 dark:bg-panel-raised">
      <input
        class="min-w-0 flex-1 truncate bg-transparent text-[13px] outline-none"
        value={url()}
        readonly
        aria-label="Link"
      />
      <button class="btn-primary shrink-0 px-4 py-1.5 text-sm" onClick={copy}>
        <Show when={copied()} fallback={<IconCopy class="size-4" />}>
          <IconCheck class="size-4" />
        </Show>
        {copied() ? "Copied" : "Copy"}
      </button>
    </div>
  );
}

/** creates a link with `onCreate`, or edits `link` with `onSave`. */
export default function LinkDialog(props: {
  open: boolean;
  title: string;
  link?: SharedLink;
  onClose: () => void;
  onSave: (options: LinkOptions) => Promise<SharedLink>;
}) {
  const [description, setDescription] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [slug, setSlug] = createSignal("");
  const [expiry, setExpiry] = createSignal<string>("keep");
  const [allowDownload, setAllowDownload] = createSignal(true);
  const [showMetadata, setShowMetadata] = createSignal(true);
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [saved, setSaved] = createSignal<SharedLink>();

  createEffect(
    () => [props.open, props.link] as const,
    ([open, link]) => {
      if (!open) return;
      setDescription(link?.description ?? "");
      setPassword(link?.password ?? "");
      setSlug(link?.slug ?? "");
      setExpiry(link ? "keep" : "Never");
      setAllowDownload(link?.allowDownload ?? true);
      setShowMetadata(link?.showMetadata ?? true);
      setError(undefined);
      setSaved(undefined);
    },
  );

  const save = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const duration = expiries.find(([label]) => label === expiry())?.[1];
      const options: LinkOptions = {
        description: description().trim() || null,
        password: password() || null,
        // gallery clears the slug of an edited link when it is not sent.
        slug: slug().trim() || null,
        allowDownload: showMetadata() && allowDownload(),
        showMetadata: showMetadata(),
      };
      if (expiry() !== "keep") options.expiresAt = duration ? new Date(Date.now() + duration).toISOString() : null;
      setSaved(await props.onSave(options));
    } catch (error) {
      setError(
        (error as Error).message === "Failed to save shared link"
          ? "That custom address is already taken."
          : (error as Error).message,
      );
    } finally {
      setBusy(false);
    }
  };

  const expiresLabel = () =>
    props.link?.expiresAt
      ? `Keep, expires ${new Date(props.link.expiresAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}`
      : "Keep, never expires";

  return (
    <Dialog
      open={props.open}
      title={saved() ? "Link ready" : props.title}
      onClose={props.onClose}
      footer={
        <Show
          when={!saved()}
          fallback={
            <button class="btn-primary py-2" onClick={props.onClose}>
              Done
            </button>
          }
        >
          <button class="btn-quiet" onClick={props.onClose}>
            Cancel
          </button>
          <button class="btn-primary py-2" disabled={busy()} onClick={save}>
            {props.link ? "Save" : "Create link"}
          </button>
        </Show>
      }
    >
      <Show
        when={saved()}
        fallback={
          <div class="flex flex-col gap-4">
            <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium muted">Description</span>
              <input
                class="field"
                value={description()}
                placeholder="Optional"
                onInput={(e) => setDescription(e.currentTarget.value)}
              />
            </label>
            <div class="grid gap-4 sm:grid-cols-2">
              <label class="flex flex-col gap-1.5">
                <span class="text-[13px] font-medium muted">Expires</span>
                <select class="field" value={expiry()} onChange={(e) => setExpiry(e.currentTarget.value)}>
                  <Show when={props.link}>
                    <option value="keep">{expiresLabel()}</option>
                  </Show>
                  <For each={expiries}>{(entry) => <option value={entry[0]}>{entry[0]}</option>}</For>
                </select>
              </label>
              <label class="flex flex-col gap-1.5">
                <span class="text-[13px] font-medium muted">Password</span>
                <input
                  class="field"
                  type="text"
                  autocomplete="off"
                  value={password()}
                  placeholder="None"
                  onInput={(e) => setPassword(e.currentTarget.value)}
                />
              </label>
            </div>
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium muted">Custom address</span>
              <div class="field flex items-center gap-1 p-0 pl-4">
                <span class="shrink-0 text-[15px] faint">/s/</span>
                <input
                  class="min-w-0 flex-1 bg-transparent py-3 pr-4 outline-none"
                  value={slug()}
                  placeholder="optional-name"
                  onInput={(e) => setSlug(e.currentTarget.value)}
                />
              </div>
            </label>
            <div class="divide-y divide-hairline dark:divide-hairline-dark">
              <Toggle
                label="Show metadata"
                hint="Dates, places and camera details."
                checked={showMetadata()}
                onChange={setShowMetadata}
              />
              <Toggle
                label="Allow downloads"
                hint={showMetadata() ? "Visitors can save the originals." : "Needs metadata, originals carry it."}
                checked={showMetadata() && allowDownload()}
                disabled={!showMetadata()}
                onChange={setAllowDownload}
              />
            </div>
          </div>
        }
      >
        {(link) => (
          <div class="flex flex-col gap-3 pb-2">
            <p class="text-[15px] muted">
              Anyone with this link can see {link().type === "ALBUM" ? "the album" : "these photos"}.
            </p>
            <CopyLink link={link()} />
          </div>
        )}
      </Show>
    </Dialog>
  );
}
