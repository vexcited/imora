// gallery's zod 4.4.3 schemas, as dev/contract.ts copies them from its dtos, against imora's
// validators, see crates/imora-library/benches/validation.rs and crates/imora-assets/benches.
import { readFileSync } from 'node:fs';
import { schemas } from '../../dev/contract.ts';
import { bench } from './harness.mjs';

const fixture = JSON.parse(readFileSync(new URL('../fixtures/validation.json', import.meta.url), 'utf8'));
const bucket = schemas.timeBucket;
if (!bucket.safeParse(fixture.timeBucketQuery).success || bucket.safeParse(fixture.badTimeBucketQuery).success) throw new Error('fixture');
bench('imora-library', 'validate a timeline bucket query', () => bucket.safeParse(fixture.timeBucketQuery).success);
bench('imora-library', 'reject an invalid timeline bucket query', () => !bucket.safeParse(fixture.badTimeBucketQuery).success);

const ids = Array.from({ length: 100 }, (_, i) => `0b2c4d6e-8f10-4a12-9b14-${String(i).padStart(12, '0')}`);
const body = { ids, isFavorite: true, rating: 4, description: 'Summer in Lisbon' };
if (!schemas.assetBulkUpdate.safeParse(body).success) throw new Error('fixture');
bench('imora-assets', 'validate a bulk update of 100 photos', () => schemas.assetBulkUpdate.safeParse(body).success);
