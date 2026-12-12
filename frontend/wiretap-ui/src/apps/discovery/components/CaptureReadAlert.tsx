import { useTranslation } from "react-i18next";
import { Alert } from "../../../components/Alert";

export default function CaptureReadAlert() {
  const { t } = useTranslation("discovery");
  return (
    <Alert tone="danger" size="sm" banner>
      {t("errors.captureReadFailed")}
    </Alert>
  );
}
