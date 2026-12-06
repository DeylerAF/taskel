import type { MetaDto } from '@/types/api';
import { api } from './client';

/** `GET /api/v1/meta`: the server name, version and feature flags (generated type, docs/SPEC.md section 3). */
export function getMeta(): Promise<MetaDto> {
  return api<MetaDto>('/api/v1/meta');
}
