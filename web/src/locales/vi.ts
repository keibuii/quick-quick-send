// Vietnamese UI strings. Keys are English and grouped by screen; every
// other locale must provide the same keys (see `Messages`).
export const vi = {
  'app.title': 'QuicQuicSend',
  'app.tagline': 'Gửi ảnh và file gốc tới nhiều người, mã hóa đầu-cuối.',
  'app.underConstruction': 'Ứng dụng đang được xây dựng.',
  'update.available': 'Đã có phiên bản mới.',
  'update.reload': 'Tải lại',
  'update.later': 'Để sau',
} as const;

export type MessageKey = keyof typeof vi;
export type Messages = Record<MessageKey, string>;
