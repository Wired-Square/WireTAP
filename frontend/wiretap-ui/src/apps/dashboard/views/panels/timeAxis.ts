import type uPlot from "uplot";
import i18n from "i18next";

const MINUTE_S = 60;
const DAY_S = 86_400;

function tickLabel(date: Date, incrementS: number): string {
  const language = i18n.language;
  if (incrementS >= DAY_S) return date.toLocaleDateString(language);
  if (incrementS < 1) {
    const seconds = date.toLocaleTimeString(language, { minute: "2-digit", second: "2-digit" });
    return `${seconds}.${String(date.getMilliseconds()).padStart(3, "0")}`;
  }
  return date.toLocaleTimeString(language, {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    ...(incrementS < MINUTE_S && { second: "2-digit" }),
  });
}

/** A time axis whose ticks show the time, with the date once, under the first. */
export const timeXAxis: Pick<uPlot.Axis, "space" | "values"> = {
  space: 80,
  values: (_u, splits, _axisIdx, _space, incrementS) =>
    splits.map((split, i) => {
      const date = new Date(split * 1000);
      const label = tickLabel(date, incrementS);
      return i === 0 && incrementS < DAY_S ? `${label}\n${date.toLocaleDateString(i18n.language)}` : label;
    }),
};
