// ui/src/apps/catalog/views/CANFrameView.tsx

import { useTranslation } from "react-i18next";
import { labelSmallMuted, monoBody, bgSurface } from "../../../styles";
import { formatFrameId } from "../utils";
import FrameSignalsSection, { type FrameSignalsSectionProps } from "./FrameSignalsSection";
import TunnelSection, { type TunnelSectionProps } from "./TunnelSection";
import { NotesCard } from "./PropertyCard";

export type CANFrameViewProps = FrameSignalsSectionProps &
  Required<Pick<FrameSignalsSectionProps, "onAddChecksum">> &
  Omit<TunnelSectionProps, "frame">;

export default function CANFrameView({
  displayFrameIdFormat = "hex",
  onEditTunnel,
  onRemoveTunnel,
  ...signalProps
}: CANFrameViewProps) {
  const { t } = useTranslation("catalog");
  const frame = signalProps.selectedNode.metadata!.frame!;
  const inherited = new Set(frame.inheritedFields ?? []);
  const formattedId = formatFrameId(frame, displayFrameIdFormat);

  return (
    <div className="space-y-6">
      <div className="grid grid-cols-2 gap-4">
          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>{t("canFrameView.id")}</div>
            <div className={`${monoBody} flex items-center gap-2`}>
              <span>{formattedId.primary}</span>
              {formattedId.secondary && (
                <span className="text-muted text-xs">({formattedId.secondary})</span>
              )}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>{t("canFrameView.name")}</div>
            <div className={monoBody}>
              {frame.name || <span className="text-muted">{t("canFrameView.none")}</span>}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("canFrameView.lengthDlc")} <span className="text-danger">{t("canFrameView.required")}</span>
              {inherited.has("length") && (
                <span className="ml-1 text-info" title={t("canFrameView.inheritedTooltip")}>
                  {t("canFrameView.inheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {frame.length || <span className="text-warning">{t("canFrameView.notSet")}</span>}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("canFrameView.transmitter")}
              {inherited.has("transmitter") && (
                <span className="ml-1 text-info" title={t("canFrameView.inheritedTooltip")}>
                  {t("canFrameView.inheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {frame.transmitter || <span className="text-muted">{t("canFrameView.none")}</span>}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("canFrameView.interval")}
              {inherited.has("interval") && (
                <span
                  className="ml-1 text-info"
                  title={t("canFrameView.intervalInheritedTooltip")}
                >
                  {t("canFrameView.inheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {frame.interval !== undefined ? (
                t("canFrameView.intervalMs", { ms: frame.interval })
              ) : (
                <span className="text-muted">{t("canFrameView.none")}</span>
              )}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("canFrameView.extendedId")}
              {inherited.has("extended") && (
                <span
                  className="ml-1 text-info"
                  title={t("canFrameView.extendedInheritedTooltip")}
                >
                  {t("canFrameView.inheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {frame.isExtended ? t("canFrameView.yes29bit") : t("canFrameView.no11bit")}
            </div>
          </div>

          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("canFrameView.canFd")}
              {inherited.has("fd") && (
                <span
                  className="ml-1 text-info"
                  title={t("canFrameView.fdInheritedTooltip")}
                >
                  {t("canFrameView.inheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {frame.isFd ? t("canFrameView.yes") : t("canFrameView.noClassic")}
            </div>
          </div>
        </div>

      <NotesCard notes={frame.notes} />

      <TunnelSection frame={frame} displayFrameIdFormat={displayFrameIdFormat} onEditTunnel={onEditTunnel} onRemoveTunnel={onRemoveTunnel} />

      <FrameSignalsSection {...signalProps} />
    </div>
  );
}
