// ui/src/components/HeaderFieldFilter.tsx
// Reusable filter component for header fields (Direction, Source, custom fields)

import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { X } from "./icons";
import { iconSm } from "../styles/spacing";
import { labelSmall } from "../styles/typography";
import { Button, IconButton } from "./Button";

export type HeaderFieldOption = {
  /** Raw numeric value */
  value: number;
  /** Display string (e.g., "0x0", "0x1B9D4") */
  display: string;
  /** Number of frames seen with this value */
  count: number;
};

export type HeaderFieldFilterProps = {
  /** Field name to display (e.g., "Direction", "Source") */
  fieldName: string;
  /** Available options (built dynamically from seen frames) */
  options: HeaderFieldOption[];
  /** Currently selected values (empty = show all) */
  selectedValues: Set<number>;
  /** Called when a value is toggled */
  onToggle: (value: number) => void;
  /** Called to clear all filters for this field */
  onClear: () => void;
  /** Whether to show counts next to each option */
  showCounts?: boolean;
  /** Compact mode for inline display */
  compact?: boolean;
};

/**
 * A filter chip/badge component for filtering by header field values.
 * Options are built dynamically as frames arrive.
 */
export default function HeaderFieldFilter({
  fieldName,
  options,
  selectedValues,
  onToggle,
  onClear,
  showCounts = true,
  compact = false,
}: HeaderFieldFilterProps) {
  const { t } = useTranslation("common");
  const hasSelection = selectedValues.size > 0;
  const sortedOptions = useMemo(
    () => [...options].sort((a, b) => a.value - b.value),
    [options]
  );

  if (options.length === 0) {
    return null;
  }

  // Don't show filter if there's only one option
  if (options.length === 1) {
    return null;
  }

  return (
    <div className={`flex items-center gap-2 ${compact ? "" : "flex-wrap"}`}>
      <span className={labelSmall}>
        {fieldName}:
      </span>

      <div className="flex items-center gap-1 flex-wrap">
        {sortedOptions.map((option) => {
          const isSelected = selectedValues.has(option.value);
          const isActive = hasSelection ? isSelected : true;

          return (
            <Button
              key={option.value}
              onClick={() => onToggle(option.value)}
              tone="purple"
              size="sm"
              pressed={isActive}
              className="font-mono"
              title={t(isSelected ? "headerFieldFilter.hide" : "headerFieldFilter.show", { field: fieldName, value: option.display })}
            >
              {option.display}
              {showCounts && (
                <span className="ml-1 opacity-60">({option.count})</span>
              )}
            </Button>
          );
        })}

        {hasSelection && (
          <IconButton
            onClick={onClear}
            size="xs"
            title={t("headerFieldFilter.clear", { field: fieldName })}
          >
            <X className={iconSm} />
          </IconButton>
        )}
      </div>
    </div>
  );
}
