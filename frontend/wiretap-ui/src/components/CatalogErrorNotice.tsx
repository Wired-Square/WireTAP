// Copyright 2026 Wired Square Pty Ltd

import { useTranslation } from "react-i18next";
import { Alert } from "./Alert";

/** Under an app's top bar while its catalogue file will not load. */
export default function CatalogErrorNotice({ error }: { error: string | null }) {
  const { t } = useTranslation("common");
  if (!error) return null;
  return (
    <Alert tone="danger" size="sm" banner>
      <p className="font-medium">{t("catalogueFile.error")}</p>
      <p className="text-xs">{error}</p>
    </Alert>
  );
}
