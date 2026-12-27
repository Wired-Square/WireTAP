// src/apps/query/views/QueuePanel.tsx
//
// Queue panel showing queued queries with status indicators.
// Allows selection of completed queries to view results.

import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { Clock, Loader2, CheckCircle2, XCircle, Trash2, ListX } from "../../../components/icons";
import { useQueryStore } from "../stores/queryStore";
import type { QueryItem, QueryStatus } from "../../../api/query";
import { formatHumanUs } from "../../../utils/timeFormat";
import { monoBody } from "../../../styles/typography";
import { iconSm, iconMd, iconXl } from "../../../styles/spacing";
import {
  borderDivider,
  hoverBg,
  textPrimary,
  textSecondary,
  textMuted,
  textDataGreen,
  textDataAmber,
  textDanger,
} from "../../../styles/colourTokens";
import { IconButton } from "../../../components/Button";
import { useSettingsStore } from "../../settings/stores/settingsStore";

interface Props {
  onSelectQuery: (id: string) => void;
  onRemoveQuery: (id: string) => void;
}

export default function QueuePanel({ onSelectQuery, onRemoveQuery }: Props) {
  const { t } = useTranslation("query");
  const queue = useQueryStore((s) => s.queue);
  const selectedQueryId = useQueryStore((s) => s.selectedQueryId);

  // Format timestamp for display
  const formatTime = useCallback((timestamp: number) => {
    const date = new Date(timestamp);
    const hours = date.getHours().toString().padStart(2, "0");
    const minutes = date.getMinutes().toString().padStart(2, "0");
    const seconds = date.getSeconds().toString().padStart(2, "0");
    return `${hours}:${minutes}:${seconds}`;
  }, []);

  // Render empty state
  if (queue.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center h-full p-8 text-center">
        <ListX className={`${iconXl} ${textMuted} mb-4`} />
        <h3 className={`text-sm font-medium ${textPrimary} mb-2`}>{t("queue.emptyHeading")}</h3>
        <p className={`text-xs ${textSecondary} max-w-xs`}>
          {t("queue.emptyDescription")}
        </p>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-full">
      {/* Header */}
      <div className={`flex items-center justify-between px-4 py-2 ${borderDivider}`}>
        <div>
          <h2 className={`text-sm font-semibold ${textPrimary}`}>{t("queue.title")}</h2>
          <p className={`text-xs ${textSecondary}`}>
            {t("queue.summary", { count: queue.length })}
            {queue.filter((q) => q.status === "pending").length > 0 && (
              <span className={textMuted}>
                {t("queue.pendingSuffix", { count: queue.filter((q) => q.status === "pending").length })}
              </span>
            )}
          </p>
        </div>
      </div>

      {/* Queue list */}
      <div className="flex-1 overflow-auto">
        <div className="divide-y divide-default">
          {queue.map((query) => (
            <QueueItem
              key={query.id}
              query={query}
              isSelected={query.id === selectedQueryId}
              onSelect={onSelectQuery}
              onRemove={onRemoveQuery}
              formatTime={formatTime}
            />
          ))}
        </div>
      </div>
    </div>
  );
}

// Status icon component
function StatusIcon({ status }: { status: QueryStatus }) {
  switch (status) {
    case "pending":
      return <Clock className={`${iconSm} ${textMuted}`} />;
    case "running":
      return <Loader2 className={`${iconSm} ${textDataAmber} animate-spin`} />;
    case "completed":
      return <CheckCircle2 className={`${iconSm} ${textDataGreen}`} />;
    case "error":
      return <XCircle className={`${iconSm} ${textDanger}`} />;
  }
}

// Individual queue item component
interface QueueItemProps {
  query: QueryItem;
  isSelected: boolean;
  onSelect: (id: string) => void;
  onRemove: (id: string) => void;
  formatTime: (timestamp: number) => string;
}

function QueueItem({ query, isSelected, onSelect, onRemove, formatTime }: QueueItemProps) {
  const { t } = useTranslation("query");
  const useLocal = useSettingsStore((s) => s.display.timezone) !== "utc";
  const handleClick = useCallback(() => {
    onSelect(query.id);
  }, [query.id, onSelect]);

  const handleRemove = useCallback(
    (e: React.MouseEvent) => {
      e.stopPropagation();
      onRemove(query.id);
    },
    [query.id, onRemove]
  );

  const isRunning = query.status === "running";
  const resultCount = query.result_count ?? 0;
  const { start_us, end_us } = query.spec;

  return (
    <div
      onClick={handleClick}
      className={`group flex items-center gap-3 px-4 py-3 cursor-pointer ${hoverBg} transition-colors ${
        isSelected ? "ring-2 ring-inset ring-accent-primary/50 bg-accent-primary/5" : ""
      }`}
    >
      {/* Status icon */}
      <StatusIcon status={query.status} />

      {/* Query info */}
      <div className="flex-1 min-w-0">
        <div className={`${monoBody} text-xs ${textPrimary} truncate`}>
          {query.label}
        </div>
        <div className={`text-xs ${textMuted} mt-0.5`}>
          {query.status === "completed" && (
            <span className={textDataGreen}>{t("queue.results", { count: resultCount })}</span>
          )}
          {query.status === "error" && (
            <span className={`${textDanger} truncate`}>{query.error}</span>
          )}
          {query.status === "running" && <span className={textDataAmber}>{t("queue.running")}</span>}
          {query.status === "pending" && <span>{t("queue.queuedAt", { time: formatTime(query.submitted_at_ms) })}</span>}
          {query.stats && query.status === "completed" && (
            <span className={textMuted}>{t("queue.executionMs", { ms: query.stats.execution_time_ms.toLocaleString() })}</span>
          )}
        </div>
        {(start_us !== null || end_us !== null) && (
          <div className={`text-xs ${textMuted} mt-0.5 truncate`}>
            {t("queue.boundedBy", {
              start: start_us === null ? "…" : formatHumanUs(start_us, useLocal),
              end: end_us === null ? "…" : formatHumanUs(end_us, useLocal),
            })}
          </div>
        )}
      </div>

      {/* Remove button */}
      <IconButton
        onClick={handleRemove}
        variant="surface"
        className="opacity-0 group-hover:opacity-100 transition-opacity"
        title={isRunning ? t("queue.cancelTooltip") : t("queue.removeTooltip")}
      >
        <Trash2 className={iconMd} />
      </IconButton>
    </div>
  );
}
