import { YunexalClient, YunexalApiError } from "@sdk";

export const api = new YunexalClient({ baseUrl: "" });

export function getErrorMessage(err: unknown, fallback = "Request failed"): string {
  if (err instanceof YunexalApiError) return err.message || fallback;
  if (err instanceof Error) return err.message || fallback;
  return fallback;
}
