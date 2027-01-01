// Copyright 2026 Wired Square Pty Ltd

import { useTranslation } from "react-i18next";
import type { CatalogFileState } from "../generated/CatalogFileState";
import { Alert } from "./Alert";

/** Under an app's top bar while its catalogue file will not load, or may be read wrongly. */
export default function CatalogFileNotice({ state: { error, unsupportedFormat } }: { state: CatalogFileState }) {
  const { t } = useTranslation("common");
  if (error) {
    return (
      <Alert tone="danger" size="sm" banner>
        <p className="font-medium">{t("catalogueFile.error")}</p>
        <p className="text-xs">{error}</p>
      </Alert>
    );
  }
  if (!unsupportedFormat) return null;
  return (
    <Alert tone="warning" size="sm" banner>
      {t(unsupportedFormat.kind === "tooNew" ? "catalogueFile.formatTooNew" : "catalogueFile.formatUnreadable")}
    </Alert>
  );
}
