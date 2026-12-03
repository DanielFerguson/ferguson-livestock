import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const rootDir = process.cwd();
const port = process.env.E2E_PORT || '4100';

function resolveE2eDatabaseUrl() {
    if (process.env.E2E_DATABASE_URL) {
        return process.env.E2E_DATABASE_URL;
    }
    if (process.env.DATABASE_URL) {
        return process.env.DATABASE_URL;
    }
    return 'postgres://root@127.0.0.1:5432/ferguson_livestock_e2e';
}

function recreateE2eDatabase(databaseUrl) {
    const dbUrl = new URL(databaseUrl);
    const dbName = dbUrl.pathname.replace(/^\//, '');
    if (!dbName) {
        throw new Error(`Missing database name in E2E DATABASE_URL: ${databaseUrl}`);
    }

    const adminUrl = new URL(dbUrl.toString());
    adminUrl.pathname = '/postgres';

    const literalName = dbName.replace(/'/g, "''");
    const identName = dbName.replace(/"/g, '""');

    execFileSync('psql', [adminUrl.toString(), '-v', 'ON_ERROR_STOP=1', '-f', '-'], {
        input: [
            `SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '${literalName}' AND pid <> pg_backend_pid();`,
            `DROP DATABASE IF EXISTS "${identName}";`,
            `CREATE DATABASE "${identName}";`,
        ].join('\n'),
        stdio: ['pipe', 'inherit', 'inherit'],
    });
}

function resolveBinary() {
    if (process.env.E2E_BINARY) {
        return process.env.E2E_BINARY;
    }

    const candidates = [
        path.join(rootDir, 'target/release/ferguson-livestock'),
        path.join(rootDir, 'target/debug/ferguson-livestock'),
        '/tmp/cargo-build/ferguson-livestock/release/ferguson-livestock',
        '/tmp/cargo-build/ferguson-livestock/debug/ferguson-livestock',
    ];

    for (const candidate of candidates) {
        if (fs.existsSync(candidate)) {
            return candidate;
        }
    }

    return null;
}

const databaseUrl = resolveE2eDatabaseUrl();
const childEnv = { ...process.env, DATABASE_URL: databaseUrl };

recreateE2eDatabase(databaseUrl);

const bin = resolveBinary();

if (bin) {
    execFileSync(bin, ['migrate', '--force'], { stdio: 'inherit', env: childEnv });
    const child = spawn(bin, ['serve', '--host', '127.0.0.1', '--port', port], {
        stdio: ['pipe', 'inherit', 'inherit'],
        env: childEnv,
    });
    child.on('exit', (code) => process.exit(code ?? 0));
    process.on('SIGTERM', () => child.kill('SIGTERM'));
    process.on('SIGINT', () => child.kill('SIGINT'));
} else {
    execFileSync('cargo', ['run', '--', 'migrate', '--force'], { stdio: 'inherit', env: childEnv });
    const child = spawn('cargo', ['run', '--', 'serve', '--host', '127.0.0.1', '--port', port], {
        stdio: ['pipe', 'inherit', 'inherit'],
        env: childEnv,
    });
    child.on('exit', (code) => process.exit(code ?? 0));
    process.on('SIGTERM', () => child.kill('SIGTERM'));
    process.on('SIGINT', () => child.kill('SIGINT'));
}
