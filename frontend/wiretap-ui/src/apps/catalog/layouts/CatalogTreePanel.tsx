// ui/src/apps/catalog/layout/CatalogTreePanel.tsx

import React from "react";
import { Cable, FoldVertical, Network, Plus, Server, Stethoscope, UnfoldVertical } from "../../../components/icons";
import { useTranslation } from "react-i18next";
import { iconSm, iconXs } from "../../../styles/spacing";
import { emptyStateText, emptyStateHeading } from "../../../styles/typography";
import ResizableSidebar from "../../../components/ResizableSidebar";
import { FindInput, FindStatus } from "../components/FindBar";
import type { TomlNode } from "../types";
import type { Catalog, Protocol } from "../../../types/catalogModel";
import { hasFrames } from "../model";
import { Button, IconButton } from "../../../components/Button";
import { Menu, MenuItem, usePopover } from "../../../components/Menu";
import { protocolLabel, protocolTone } from "../../../utils/profileTraits";

export type CatalogTreePanelProps = {
  catalogPath: string | null;
  /** The top-level rows; a search leaves only its matches. */
  rows: TomlNode[];
  searching: boolean;
  renderTreeNode: (node: TomlNode, depth?: number) => React.ReactNode;

  // Scroll preservation
  scrollRef?: React.RefObject<HTMLDivElement | null>;
  onScroll?: (scrollTop: number) => void;

  /** Active protocol filter from the badges (null = all). */
  selectedProtocol: Protocol | null;
  setSelectedProtocol: (protocol: Protocol | null) => void;

  /** Which protocols have a configuration or frames, for the badges. */
  catalog: Catalog | null;

  onAddNode?: () => void;
  onAddFrame?: () => void;

  /** Expand every node with children. */
  onExpandAll: () => void;
  /** Collapse all nodes. */
  onCollapseAll: () => void;
};

export default function CatalogTreePanel({
  catalogPath,
  rows,
  searching,
  renderTreeNode,
  scrollRef,
  onScroll,
  selectedProtocol,
  setSelectedProtocol,
  catalog,
  onAddNode,
  onAddFrame,
  onExpandAll,
  onCollapseAll,
}: CatalogTreePanelProps) {
  const { t } = useTranslation("catalog");
  const addMenu = usePopover();

  // Protocol filter badges — shown when a protocol has config or frames.
  // Clicking one filters the tree to that protocol (toggles off when re-clicked).
  // UDS frames need no configuration of their own.
  const protocolBadges = ([
    { protocol: "can", Icon: Network },
    { protocol: "modbus", Icon: Server },
    { protocol: "serial", Icon: Cable },
    { protocol: "uds", Icon: Stethoscope },
  ] as const)
    .map((b) => ({ ...b, label: protocolLabel(b.protocol), configured: b.protocol === "uds" || !!catalog?.[b.protocol] }))
    .filter((b) => (b.protocol !== "uds" && b.configured) || hasFrames(catalog, b.protocol));

  const header = catalogPath ? (
    <>
      <div className="flex flex-wrap items-center gap-2">
        {protocolBadges.map(({ protocol, Icon, label, configured }) => {
          const active = selectedProtocol === protocol;
          return (
            <Button
              key={protocol}
              variant="outline"
              tone={protocolTone(protocol)}
              size="sm"
              pressed={active}
              onClick={() => setSelectedProtocol(active ? null : protocol)}
              title={active ? t("tree.showAllProtocols") : t("tree.filterToProtocol", { protocol: label })}
            >
              <Icon className={iconXs} />
              {label}
              {!configured && <span title={t("tree.noProtocolConfig", { protocol: label })}>!</span>}
            </Button>
          );
        })}
      </div>
      <div className="ml-auto flex items-center gap-1">
        <IconButton onClick={onExpandAll} size="sm" title={t("tree.expandAll")}>
          <UnfoldVertical className={iconSm} />
        </IconButton>
        <IconButton onClick={onCollapseAll} size="sm" title={t("tree.collapseAll")}>
          <FoldVertical className={iconSm} />
        </IconButton>
      </div>
    </>
  ) : undefined;

  return (
    <ResizableSidebar defaultWidth={320} minWidth={200} maxWidth={500} className="overflow-hidden max-w-full" header={header}>
      {catalogPath && (
        <div className="flex-shrink-0 px-4 py-3">
          <div className="flex items-center gap-2">
            <FindInput />
            {onAddFrame && onAddNode && (
              <>
                <Button {...addMenu.trigger} variant="solid" tone="primary">
                  <Plus className={iconSm} />
                  {t("tree.add")}
                </Button>
                <Menu {...addMenu.popover} align="end">
                  <MenuItem onClick={onAddFrame}>{t("tree.addFrame")}</MenuItem>
                  <MenuItem onClick={onAddNode}>{t("tree.addNode")}</MenuItem>
                </Menu>
              </>
            )}
          </div>
          <FindStatus />
        </div>
      )}

      {/* Scrollable tree section */}
      <div
        ref={scrollRef}
        className="flex-1 overflow-y-auto px-4 pb-4"
        onScroll={onScroll ? (e) => onScroll((e.target as HTMLDivElement).scrollTop) : undefined}
      >
        {!catalogPath ? (
          <p className={`${emptyStateText} ${emptyStateHeading}`}>{t("tree.openCatalogPrompt")}</p>
        ) : rows.length === 0 ? (
          !searching && <p className={`${emptyStateText} ${emptyStateHeading}`}>{t("tree.emptyStructure")}</p>
        ) : (
          <div className="space-y-1">{rows.map((node) => renderTreeNode(node, 0))}</div>
        )}
      </div>
    </ResizableSidebar>
  );
}
