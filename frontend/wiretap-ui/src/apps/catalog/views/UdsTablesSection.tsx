// ui/src/apps/catalog/views/UdsTablesSection.tsx

import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Pencil, Plus, Trash2 } from "../../../components/icons";
import { iconMd, iconSm } from "../../../styles/spacing";
import { captionMuted, sectionHeaderText } from "../../../styles";
import type { UdsTables } from "../../../types/catalogModel";
import type { UdsService } from "../../../generated/UdsService";
import type { UdsEntryTarget } from "../../../stores/catalogEditorStore";
import ConfirmDeleteDialog from "../../../dialogs/ConfirmDeleteDialog";
import { Badge } from "../../../components/Badge";
import { Button, IconButton } from "../../../components/Button";
import { Card } from "../../../components/Card";
import { Table } from "../../../components/Table";
import { UDS_TABLE_FIELDS, udsKeyText } from "../udsForms";

export type UdsTablesSectionProps = {
  tables?: UdsTables | null;
  /** The node whose tables these are; null for the file's, `[meta.uds]`. */
  node: string | null;
  onEditEntry?: (target: UdsEntryTarget) => void;
  onRemoveEntry?: (node: string | null, table: UdsEntryTarget["table"], key: number) => void;
};

export default function UdsTablesSection({ tables, node, onEditEntry, onRemoveEntry }: UdsTablesSectionProps) {
  const { t } = useTranslation("catalog");
  const [removing, setRemoving] = useState<{ table: UdsEntryTarget["table"]; key: number } | null>(null);

  return (
    <div className="space-y-3">
      <h3 className={sectionHeaderText}>{t(node === null ? "uds.fileTables" : "uds.nodeTables")}</h3>
      {(Object.keys(UDS_TABLE_FIELDS) as UdsEntryTarget["table"][]).map((table) => {
        const entries = Object.entries((tables?.[UDS_TABLE_FIELDS[table]] ?? {}) as Record<string, UdsService>).map(
          ([key, entry]) => [Number(key), entry] as const,
        );
        return (
          <Card key={table} className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-medium text-sm text-primary">{t(`uds.tables.${table}`)}</span>
              {onEditEntry && (
                <Button size="sm" onClick={() => onEditEntry({ node, table, key: null })}>
                  <Plus className={iconSm} />
                  {t("uds.addEntry")}
                </Button>
              )}
            </div>
            {entries.length === 0 ? (
              <p className={captionMuted}>{t("uds.noEntries")}</p>
            ) : (
              <Table size="sm">
                <thead>
                  <tr>
                    <th>{t("uds.key")}</th>
                    <th>{t("uds.name")}</th>
                    <th>{t("shared.notes")}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {entries.map(([key, entry]) => (
                    <tr key={key}>
                      <td className="font-mono">{udsKeyText(table, key)}</td>
                      <td>
                        <span className="flex items-center gap-2">
                          {entry.name}
                          {entry.safety && (
                            <Badge variant="outline" size="sm" title={t("uds.declaredSafetyDescription")}>
                              {t("uds.declaredSafety", { class: t(`uds.safetyClass.${entry.safety}`) })}
                            </Badge>
                          )}
                        </span>
                      </td>
                      <td>{entry.notes?.join("; ")}</td>
                      <td className="text-right">
                        {onEditEntry && (
                          <IconButton size="sm" onClick={() => onEditEntry({ node, table, key })} title={t("uds.editEntry")}>
                            <Pencil className={`${iconMd} text-secondary`} />
                          </IconButton>
                        )}
                        {onRemoveEntry && (
                          <IconButton size="sm" tone="danger" onClick={() => setRemoving({ table, key })} title={t("uds.removeEntry")}>
                            <Trash2 className={`${iconMd} text-danger`} />
                          </IconButton>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
          </Card>
        );
      })}
      <ConfirmDeleteDialog
        open={removing !== null}
        title={t("uds.removeEntry")}
        messageKey="catalog:uds.removeEntryMessage"
        name={removing ? udsKeyText(removing.table, removing.key) : undefined}
        confirmText={t("common:actions.remove")}
        onCancel={() => setRemoving(null)}
        onConfirm={() => {
          if (removing) onRemoveEntry?.(node, removing.table, removing.key);
          setRemoving(null);
        }}
      />
    </div>
  );
}
