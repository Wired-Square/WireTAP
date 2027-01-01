// ui/src/apps/catalog/components/FindBar.tsx

import { useTranslation } from "react-i18next";
import { Search, ChevronUp, ChevronDown } from "../../../components/icons";
import { iconSm } from "../../../styles/spacing";
import { useCatalogEditorStore } from "../../../stores/catalogEditorStore";
import { IconButton } from "../../../components/Button";
import { Input } from "../../../components/forms";

const SEARCH_INPUT_ID = "catalog-tree-search";

/** Focus the sidebar's search box, if it is on screen. */
export function focusTreeSearch() {
  const input = document.getElementById(SEARCH_INPUT_ID) as HTMLInputElement | null;
  input?.focus();
  input?.select();
}

export function FindInput() {
  const { t } = useTranslation("common");
  const query = useCatalogEditorStore((s) => s.ui.find.query);
  const closeFind = useCatalogEditorStore((s) => s.closeFind);
  const setFindQuery = useCatalogEditorStore((s) => s.setFindQuery);
  const findNext = useCatalogEditorStore((s) => s.findNext);
  const findPrevious = useCatalogEditorStore((s) => s.findPrevious);

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") closeFind();
    else if (e.key === "Enter") (e.shiftKey ? findPrevious : findNext)();
  };

  return (
    <div className="relative flex-1 min-w-0">
      <Search className={`${iconSm} absolute left-2 top-1/2 -translate-y-1/2 text-muted pointer-events-none`} />
      <Input
        id={SEARCH_INPUT_ID}
        type="text"
        value={query}
        onChange={(e) => setFindQuery(e.target.value)}
        onKeyDown={handleKeyDown}
        placeholder={t("findBar.placeholderCatalog")}
        aria-label={t("findBar.placeholderCatalog")}
        className="pl-7"
      />
    </div>
  );
}

/** Where the search has got to, and the buttons that step it. Nothing without a search. */
export function FindStatus() {
  const { t } = useTranslation("common");
  const find = useCatalogEditorStore((s) => s.ui.find);
  const findNext = useCatalogEditorStore((s) => s.findNext);
  const findPrevious = useCatalogEditorStore((s) => s.findPrevious);
  if (!find.narrowed) return null;
  const total = find.matches.length;

  return (
    <div className="flex items-center gap-1 mt-2">
      <span role="status" className="mr-auto text-xs text-muted tabular-nums">
        {total > 0 ? t("findBar.currentOfTotal", { current: find.currentIndex + 1, total }) : t("findBar.noResults")}
      </span>
      <IconButton onClick={findPrevious} disabled={total === 0} size="sm" title={t("findBar.previous")}>
        <ChevronUp className={iconSm} />
      </IconButton>
      <IconButton onClick={findNext} disabled={total === 0} size="sm" title={t("findBar.next")}>
        <ChevronDown className={iconSm} />
      </IconButton>
    </div>
  );
}
