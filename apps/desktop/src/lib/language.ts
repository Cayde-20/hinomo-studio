import { createContext, useContext } from "react";
import { translate, type MessageKey } from "./i18n";

export const LanguageContext = createContext((key: MessageKey) => translate("en", key));
export function useTranslation() {
  return useContext(LanguageContext);
}

export const stageNames = {
  watermark_removal: "watermark",
  mosaic_restoration: "mosaic",
  upscaling: "upscale",
  speech_recognition: "speech",
  subtitle_translation: "translation",
} as const;
