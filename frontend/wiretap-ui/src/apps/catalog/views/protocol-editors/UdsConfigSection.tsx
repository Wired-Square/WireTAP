// ui/src/apps/catalog/views/protocol-editors/UdsConfigSection.tsx

import { useTranslation } from "react-i18next";
import type { UdsFrameConfig } from "../../types";
import { caption } from "../../../../styles";
import { FormField, Input, Select } from "../../../../components/forms";

export type UdsConfigSectionProps = {
  config: UdsFrameConfig;
  onChange: (config: UdsFrameConfig) => void;
  /** Declared nodes; none chosen means every ECU in the file. */
  availableNodes: string[];
};

export default function UdsConfigSection({ config, onChange, availableNodes }: UdsConfigSectionProps) {
  const { t } = useTranslation("catalog");
  const set = (patch: Partial<UdsFrameConfig>) => onChange({ ...config, ...patch });
  const text = (key: "key" | "name" | "request" | "response" | "sessions" | "security", placeholder?: string) => (
    <Input
      type="text"
      value={config[key] ?? ""}
      onChange={(e) => set({ [key]: e.target.value || undefined })}
      size="lg"
      mono={key !== "key" && key !== "name"}
      placeholder={placeholder}
    />
  );

  return (
    <div className="grid grid-cols-2 gap-4">
      <FormField label={t("udsFrame.key")} required>
        {text("key", t("udsFrame.keyPlaceholder"))}
      </FormField>
      <FormField label={t("udsFrame.name")}>{text("name", t("udsFrame.namePlaceholder"))}</FormField>
      <FormField label={t("udsFrame.request")} required>
        {text("request", "22 F1 90")}
        <p className={`${caption} mt-1`}>{t("udsFrame.requestHint")}</p>
      </FormField>
      <FormField label={t("udsFrame.side")}>
        <Select value={config.side} onChange={(e) => set({ side: e.target.value as UdsFrameConfig["side"] })} size="lg">
          <option value="response">{t("udsFrame.sides.response")}</option>
          <option value="request">{t("udsFrame.sides.request")}</option>
        </Select>
      </FormField>
      <FormField label={t("udsFrame.node")}>
        <Select value={config.node ?? ""} onChange={(e) => set({ node: e.target.value || undefined })} size="lg">
          <option value="">{t("udsFrame.everyEcu")}</option>
          {availableNodes.map((node) => (
            <option key={node} value={node}>
              {node}
            </option>
          ))}
        </Select>
      </FormField>
      <FormField label={t("udsFrame.response")}>
        {text("response")}
        <p className={`${caption} mt-1`}>{t("udsFrame.responseHint")}</p>
      </FormField>
      <FormField label={t("udsFrame.sessions")}>
        {text("sessions", "03")}
        <p className={`${caption} mt-1`}>{t("udsFrame.sessionsHint")}</p>
      </FormField>
      <FormField label={t("udsFrame.security")}>{text("security", "01")}</FormField>
    </div>
  );
}
