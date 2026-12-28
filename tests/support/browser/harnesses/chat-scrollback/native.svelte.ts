export function acquireSyncedMap(key: string) {
	return {
		name: key,
		mode: 'onDemand' as const,
		ready: true,
		revision: 1,
		initialized: Promise.resolve(),
		released: false,
		get: () => undefined,
		resolveAlias: () => null,
		getByAlias: () => undefined,
		prefetch: () => {},
		release: () => Promise.resolve()
	};
}

export const useSyncedMap = acquireSyncedMap;
export async function closeAllSyncedMaps() {}

export const appErrors = {
	capture() {}
};

export async function openUrl() {}

export const commands = {
	formatChatTimestamps: async (locale: string, style: string, timestamps: string[]) => ({
		status: 'ok' as const,
		data: {
			format: { locale, style, time_zone_revision: 0 },
			labels: timestamps.map(() => '12:00')
		}
	})
};

export default { debug() {}, info() {}, error() {} };
