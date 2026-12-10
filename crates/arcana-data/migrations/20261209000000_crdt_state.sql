-- Replicated CRDT state per synced entity (arcana-sync `CrdtDocument` as JSON): the vector
-- clock plus one last-writer-wins register per field. Merging two replicas' documents is
-- commutative, associative and idempotent, so replicas converge whatever order changes arrive.
CREATE TABLE "CrdtState" (
    "EntityType" TEXT NOT NULL,
    "SyncId" TEXT NOT NULL,
    "StateJson" TEXT NOT NULL,
    "UpdatedAt" TEXT NOT NULL,
    CONSTRAINT "PK_CrdtState" PRIMARY KEY ("EntityType", "SyncId")
);
