/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import i18next, { type i18n as I18nInstance } from 'i18next'

export const profileAgeTranslations = {
  "en": {
    "age public key": "age public key",
    "Share this key to receive encrypted content. The platform manages your private key.": "Share this key to receive encrypted content. The platform manages your private key.",
    "Copy public key": "Copy public key",
    "Public key copied": "Public key copied",
    "Copy failed. Select the public key and copy it manually.": "Copy failed. Select the public key and copy it manually."
  },
  "zh-CN": {
    "age public key": "age 公钥",
    "Share this key to receive encrypted content. The platform manages your private key.": "分享此公钥以接收加密内容。私钥由平台托管。",
    "Copy public key": "复制公钥",
    "Public key copied": "公钥已复制",
    "Copy failed. Select the public key and copy it manually.": "复制失败。请选择公钥并手动复制。"
  },
  "zh-TW": {
    "age public key": "age 公鑰",
    "Share this key to receive encrypted content. The platform manages your private key.": "分享此公鑰以接收加密內容。私鑰由平台託管。",
    "Copy public key": "複製公鑰",
    "Public key copied": "公鑰已複製",
    "Copy failed. Select the public key and copy it manually.": "複製失敗。請選取公鑰並手動複製。"
  },
  "fr": {
    "age public key": "Clé publique age",
    "Share this key to receive encrypted content. The platform manages your private key.": "Partagez cette clé pour recevoir du contenu chiffré. La plateforme gère votre clé privée.",
    "Copy public key": "Copier la clé publique",
    "Public key copied": "Clé publique copiée",
    "Copy failed. Select the public key and copy it manually.": "Échec de la copie. Sélectionnez la clé publique et copiez-la manuellement."
  },
  "ja": {
    "age public key": "age 公開鍵",
    "Share this key to receive encrypted content. The platform manages your private key.": "この公開鍵を共有すると、暗号化されたコンテンツを受け取れます。秘密鍵はプラットフォームが管理します。",
    "Copy public key": "公開鍵をコピー",
    "Public key copied": "公開鍵をコピーしました",
    "Copy failed. Select the public key and copy it manually.": "コピーできませんでした。公開鍵を選択して手動でコピーしてください。"
  },
  "ru": {
    "age public key": "Открытый ключ age",
    "Share this key to receive encrypted content. The platform manages your private key.": "Передайте этот ключ, чтобы получать зашифрованные материалы. Закрытым ключом управляет платформа.",
    "Copy public key": "Скопировать открытый ключ",
    "Public key copied": "Открытый ключ скопирован",
    "Copy failed. Select the public key and copy it manually.": "Не удалось скопировать. Выделите открытый ключ и скопируйте его вручную."
  },
  "vi": {
    "age public key": "Khóa công khai age",
    "Share this key to receive encrypted content. The platform manages your private key.": "Chia sẻ khóa này để nhận nội dung được mã hóa. Nền tảng quản lý khóa riêng của bạn.",
    "Copy public key": "Sao chép khóa công khai",
    "Public key copied": "Đã sao chép khóa công khai",
    "Copy failed. Select the public key and copy it manually.": "Sao chép thất bại. Hãy chọn khóa công khai và sao chép thủ công."
  }
} as const

const registered = new WeakSet<I18nInstance>()

export function registerProfileAgeTranslations(instance: I18nInstance = i18next) {
  if (registered.has(instance)) return
  for (const [language, translations] of Object.entries(profileAgeTranslations)) {
    instance.addResourceBundle(language, 'translation', translations, true, true)
  }
  registered.add(instance)
}
