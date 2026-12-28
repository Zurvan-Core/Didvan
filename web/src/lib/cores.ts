import { apiFetch } from "./api";
export type Profile = {
  id: string;
  name: string;
  revision: number;
  inbound_ids: string[];
  node_ids: string[];
};
export const coresQuery = {
  queryKey: ["cores"],
  queryFn: () => apiFetch<Profile[]>("/cores"),
};
