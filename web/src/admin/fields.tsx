// the building blocks of the system settings sections.

import type { JSX } from "@solidjs/web";
import { For, Show } from "solid-js";

import type { SystemConfig } from "./api";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type Section = {
  key: string;
  paths: string[];
  render: (draft: SystemConfig, set: (path: string, value: any) => void, save: () => Promise<void>) => JSX.Element;
};

export const get = (config: SystemConfig, path: string) => path.split(".").reduce((value, key) => value?.[key], config);

export function Text(props: {
  label: string;
  hint?: string;
  value: string;
  onChange: (value: string) => void;
  type?: string;
  placeholder?: string;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <input
        class="field"
        type={props.type ?? "text"}
        value={props.value ?? ""}
        placeholder={props.placeholder}
        onInput={(e) => props.onChange(e.currentTarget.value)}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

export function NumberField(props: {
  label: string;
  hint?: string;
  value: number | null;
  onChange: (value: number | null) => void;
  nullable?: boolean;
  min?: number;
  max?: number;
  step?: number | "any";
  disabled?: boolean;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <input
        class="field max-w-48"
        type="number"
        min={props.min}
        max={props.max}
        step={props.step}
        disabled={props.disabled}
        value={props.value ?? ""}
        onInput={(e) => {
          const raw = e.currentTarget.value.trim();
          props.onChange(raw === "" && props.nullable ? null : Number(raw));
        }}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

export function Select(props: {
  label: string;
  hint?: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <select class="field max-w-72" value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
        <For each={props.options}>{([value, label]) => <option value={value}>{label}</option>}</For>
      </select>
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

export function Group(props: { title: string; description?: string; children: JSX.Element }) {
  return (
    <section>
      <h2 class="section-label">{props.title}</h2>
      <div class="surface px-5 py-3 sm:px-6">
        <Show when={props.description}>
          <p class="pb-1 pt-2 text-[14px] muted">{props.description}</p>
        </Show>
        {props.children}
      </div>
    </section>
  );
}

/** several values picked from a list, gallery's multi selects. */
export function Checks<T extends string | number>(props: {
  label: string;
  hint?: string;
  value: T[];
  options: [T, string][];
  onChange: (value: T[]) => void;
}) {
  const toggle = (option: T, on: boolean) =>
    props.onChange(
      on
        ? props.options.map(([v]) => v).filter((v) => v === option || props.value.includes(v))
        : props.value.filter((v) => v !== option),
    );
  return (
    <fieldset class="flex flex-col gap-1.5 py-2">
      <legend class="text-[13px] font-medium">{props.label}</legend>
      <div class="flex flex-wrap gap-x-4 gap-y-1.5 pt-1.5">
        <For each={props.options}>
          {([value, label]) => (
            <label class="flex items-center gap-2 text-[14px]">
              <input
                type="checkbox"
                class="size-4 accent-amethyst"
                checked={props.value.includes(value)}
                onChange={(e) => toggle(value, e.currentTarget.checked)}
              />
              {label}
            </label>
          )}
        </For>
      </div>
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </fieldset>
  );
}

export function TextArea(props: {
  label: string;
  hint?: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <textarea
        class="field min-h-32 font-mono text-[13px]"
        value={props.value ?? ""}
        placeholder={props.placeholder}
        onInput={(e) => props.onChange(e.currentTarget.value)}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

/** an ordered list of text values, gallery's machine learning urls. */
export function TextList(props: {
  label: string;
  hint?: string;
  value: string[];
  onChange: (value: string[]) => void;
  placeholder?: string;
  add?: string;
  /** how many rows must stay, 1 by default. */
  minimum?: number;
}) {
  const change = (index: number, text: string) => props.onChange(props.value.map((v, i) => (i === index ? text : v)));
  return (
    <div class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      {/* by position: a row stays the same input while its text changes. */}
      <For each={props.value} keyed={false}>
        {(value, index) => (
          <div class="flex gap-2">
            <input
              class="field flex-1"
              value={value()}
              placeholder={props.placeholder}
              onInput={(e) => change(index, e.currentTarget.value)}
            />
            <button
              class="btn-quiet"
              disabled={props.value.length <= (props.minimum ?? 1)}
              aria-label="Remove"
              onClick={() => props.onChange(props.value.filter((_, i) => i !== index))}
            >
              Remove
            </button>
          </div>
        )}
      </For>
      <button class="btn-quiet w-fit" onClick={() => props.onChange([...props.value, ""])}>
        {props.add ?? "Add URL"}
      </button>
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </div>
  );
}
