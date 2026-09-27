const timeFormat = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });

/** how long ago `date` was, like "3 hours ago". */
export function ago(date: string) {
  const seconds = (Date.parse(date) - Date.now()) / 1000;
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["year", 31_536_000],
    ["month", 2_592_000],
    ["day", 86_400],
    ["hour", 3_600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return timeFormat.format(Math.round(seconds / size), unit);
  }
  return timeFormat.format(0, "second");
}
