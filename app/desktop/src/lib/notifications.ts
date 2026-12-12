// Recent-activity notifications feeding the titlebar bell popover.
// Every toast also lands here, newest first (reference build behaviour).
export interface AppNotification {
	id: number;
	message: string;
	tone: "info" | "error";
	at: number;
}

export const MAX_NOTIFICATIONS = 8;
