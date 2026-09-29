// bullmq 5.81.3, gallery's version: `Queue.add`, and a manual `Worker` fetching and completing, the
// same scripts imora's client runs, see crates/imora-bullmq/benches.
import { Queue, Worker } from 'bullmq';
import IORedis from 'ioredis';
import { benchAsync } from './harness.mjs';

const url = process.env.REDIS_URL ?? 'redis://127.0.0.1:6390/15';
const connection = new IORedis(url, { maxRetriesPerRequest: null });
const prefix = 'bench_gallery';
const queue = new Queue('thumbnailGeneration', { connection, prefix });
const worker = new Worker('thumbnailGeneration', null, { connection, prefix, autorun: false });
const data = { id: '0b2c4d6e-8f10-4a12-9b14-16c18d20e222', source: 'upload' };
const opts = { removeOnComplete: true };
const flush = async () => {
  const keys = await connection.keys(`${prefix}:*`);
  if (keys.length) await connection.del(...keys);
};

await benchAsync('imora-bullmq', 'redis ping round trip', () => connection.ping());
await flush();
await benchAsync('imora-bullmq', 'add a job', () => queue.add('AssetGenerateThumbnails', data, opts));
await flush();
await benchAsync('imora-bullmq', 'add, fetch and complete a job', async () => {
  await queue.add('AssetGenerateThumbnails', data, opts);
  const job = await worker.getNextJob('bench-token');
  await job.moveToCompleted(null, 'bench-token', false);
});
await flush();
await worker.close();
await queue.close();
connection.disconnect();
