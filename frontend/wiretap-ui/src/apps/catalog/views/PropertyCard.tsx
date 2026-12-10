// ui/src/apps/catalog/views/PropertyCard.tsx

import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { labelSmall, labelSmallMuted, monoBody, bgSurface } from "../../../styles";

export function PropertyCard({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className={`p-4 ${bgSurface} rounded-lg`}>
      <div className={labelSmallMuted}>{label}</div>
      <div className={monoBody}>{children}</div>
    </div>
  );
}

export function NotesCard({ notes }: { notes?: readonly string[] }) {
  const { t } = useTranslation("catalog");
  if (!notes?.length) return null;
  return (
    <div className={`p-4 ${bgSurface} rounded-lg`}>
      <div className={`${labelSmall} mb-2`}>{t("shared.notes")}</div>
      <div className="text-sm text-secondary whitespace-pre-wrap">{notes.join("\n")}</div>
    </div>
  );
}
