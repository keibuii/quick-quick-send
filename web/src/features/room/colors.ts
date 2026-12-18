/** One colour per seat; they repeat if the server ever allows more seats. */
const SEAT_COLORS = ['#f26b4e', '#e8a800', '#3f93e8', '#9b63d8', '#d9508f'] as const;

const AWAY_COLOR = '#8b9391';

export function seatColor(seat: number, online = true): string {
  return online ? (SEAT_COLORS[seat % SEAT_COLORS.length] ?? AWAY_COLOR) : AWAY_COLOR;
}

/** First letter for the avatar; keeps accents and emoji whole. */
export function initial(name: string): string {
  return (Array.from(name.trim())[0] ?? '?').toUpperCase();
}
