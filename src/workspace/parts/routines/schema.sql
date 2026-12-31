        CREATE TABLE routine (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            instructions TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'time',
            schedule TEXT,
            tz TEXT,
            trigger_json TEXT NOT NULL DEFAULT '{}',
            project TEXT REFERENCES project,
            engine TEXT,
            model TEXT,
            access TEXT NOT NULL DEFAULT 'guard',
            plan_ok INTEGER NOT NULL DEFAULT 0,
            catch_up INTEGER NOT NULL DEFAULT 1,
            delivery TEXT NOT NULL DEFAULT 'task',
            target_task TEXT REFERENCES task,
            own_task TEXT REFERENCES task,
            budget_json TEXT NOT NULL DEFAULT '{}',
            enabled INTEGER NOT NULL DEFAULT 1,
            paused_reason TEXT,
            proposal_ask TEXT,
            next_due REAL,
            last_due REAL,
            last_run REAL,
            consecutive_failures INTEGER NOT NULL DEFAULT 0,
            alerted_streak INTEGER NOT NULL DEFAULT 0,
            budget_warned_day TEXT,
            budget_warned_week TEXT,
            made REAL NOT NULL,
            changed REAL NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX routine_due ON routine (deleted, enabled, next_due);

        CREATE TABLE routine_run (
            id TEXT PRIMARY KEY,
            routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE,
            slot_key TEXT NOT NULL,
            reason TEXT NOT NULL,
            status TEXT NOT NULL,
            stage0_skipped INTEGER NOT NULL DEFAULT 0,
            coalesced_slots INTEGER NOT NULL DEFAULT 0,
            task TEXT REFERENCES task,
            summary TEXT NOT NULL DEFAULT '',
            error TEXT,
            diff_text TEXT,
            diff_blob TEXT,
            tokens_in INTEGER NOT NULL DEFAULT 0,
            tokens_out INTEGER NOT NULL DEFAULT 0,
            cost_cents REAL NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            resumable INTEGER NOT NULL DEFAULT 0,
            checkpoint_json TEXT NOT NULL DEFAULT '{}',
            digest_id TEXT,
            started REAL NOT NULL,
            ended REAL,
            UNIQUE(routine, slot_key)
        );
        CREATE INDEX routine_run_by_routine ON routine_run (routine, started DESC);
        CREATE INDEX routine_run_by_task ON routine_run (task);

        CREATE TABLE routine_alert (
            id TEXT PRIMARY KEY,
            routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE,
            kind TEXT NOT NULL,
            message TEXT NOT NULL,
            at REAL NOT NULL
        );
        CREATE INDEX routine_alert_routine ON routine_alert (routine, at DESC);

        CREATE TABLE routine_watch_state (
            routine TEXT PRIMARY KEY REFERENCES routine ON DELETE CASCADE,
            url TEXT NOT NULL,
            etag TEXT,
            last_modified TEXT,
            content_hash TEXT,
            normalized_text TEXT,
            checked_at REAL NOT NULL,
            changed_at REAL
        );

        CREATE TABLE routine_file_seen (
            routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE,
            path TEXT NOT NULL,
            size INTEGER NOT NULL,
            mtime_ns INTEGER NOT NULL,
            inode INTEGER NOT NULL,
            status TEXT NOT NULL,
            first_seen REAL NOT NULL,
            processed_at REAL,
            PRIMARY KEY (routine, path)
        );

        CREATE TABLE routine_digest (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            body TEXT NOT NULL,
            run_count INTEGER NOT NULL,
            at REAL NOT NULL
        );

        CREATE TABLE routine_memory_version (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE,
            sha256 TEXT NOT NULL,
            content TEXT NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            at REAL NOT NULL
        );
        CREATE INDEX routine_memory_ver ON routine_memory_version (routine, id DESC);
