-- Concurrent versions waiting to be settled ("keep-both" lists them in the status bar).
ALTER TABLE "CrdtState" ADD COLUMN "HasConflict" INTEGER NOT NULL DEFAULT 0;

-- Received documents whose entity row could not be written yet (for example a unique code
-- already used by another local row). The transport delivers each change once, so they are
-- kept here and retried every sync round.
CREATE TABLE "CrdtDeferred" (
    "EntityType" TEXT NOT NULL,
    "SyncId" TEXT NOT NULL,
    "StateJson" TEXT NOT NULL,
    "ReceivedAt" TEXT NOT NULL,
    CONSTRAINT "PK_CrdtDeferred" PRIMARY KEY ("EntityType", "SyncId")
);

-- Being offline used to count as a failed attempt, so after five rounds without the shared
-- folder a queued write was never sent. Give those rows (Status 3 = Failed) another chance.
UPDATE "SyncQueue" SET "RetryCount" = 0 WHERE "Status" = 3;
