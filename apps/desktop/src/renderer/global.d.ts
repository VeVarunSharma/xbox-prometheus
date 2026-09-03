import type { PrometheusApi } from "../shared/api.js";

declare module "*.css";

declare global {
  interface Window {
    prometheus: PrometheusApi;
  }
}

export {};
