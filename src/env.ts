import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	PUBLIC_DEBUG_LOGS: { public: true, static: true },
	PUBLIC_TRACE_LOGS: { public: true, static: true },
	PUBLIC_UPDATE_INSTALL_MODE: { public: true, static: true }
});
