-- The panel's activity tables have no identifier, so nothing can refer to a single entry.
ALTER TABLE "admin_activities" ADD COLUMN "activity_manager_uuid" uuid DEFAULT gen_random_uuid() NOT NULL;
ALTER TABLE "server_activities" ADD COLUMN "activity_manager_uuid" uuid DEFAULT gen_random_uuid() NOT NULL;
ALTER TABLE "user_activities" ADD COLUMN "activity_manager_uuid" uuid DEFAULT gen_random_uuid() NOT NULL;

CREATE UNIQUE INDEX "admin_activities_activity_manager_uuid_idx" ON "admin_activities" ("activity_manager_uuid");
CREATE UNIQUE INDEX "server_activities_activity_manager_uuid_idx" ON "server_activities" ("activity_manager_uuid");
CREATE UNIQUE INDEX "user_activities_activity_manager_uuid_idx" ON "user_activities" ("activity_manager_uuid");

-- Panels before 1.3.0 have no team log. The extension adds this itself if the table appears later.
ALTER TABLE IF EXISTS "team_activities" ADD COLUMN "activity_manager_uuid" uuid DEFAULT gen_random_uuid() NOT NULL
	CONSTRAINT "team_activities_activity_manager_uuid_idx" UNIQUE;

-- One row per action. These rows are never changed or removed by the extension.
CREATE TABLE "activity_manager_batches" (
	"uuid" uuid PRIMARY KEY DEFAULT gen_random_uuid(),
	"action" varchar(16) NOT NULL,
	"log" varchar(16),
	"actor_uuid" uuid REFERENCES "users"("uuid") ON DELETE SET NULL,
	"actor_name" text NOT NULL,
	"reason" text,
	"details" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"entry_count" bigint DEFAULT 0 NOT NULL,
	"created" timestamp with time zone DEFAULT now() NOT NULL
);

CREATE INDEX "activity_manager_batches_created_idx" ON "activity_manager_batches" ("created");
CREATE INDEX "activity_manager_batches_actor_uuid_idx" ON "activity_manager_batches" ("actor_uuid");

-- One row per entry touched by an action. Purging clears "before" and "after" but keeps the row.
CREATE TABLE "activity_manager_changes" (
	"id" bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
	"batch_uuid" uuid NOT NULL REFERENCES "activity_manager_batches"("uuid"),
	"log" varchar(16) NOT NULL,
	"entry_uuid" uuid NOT NULL,
	"before" jsonb,
	"after" jsonb,
	"undone" timestamp with time zone,
	"purged" timestamp with time zone,
	CONSTRAINT "activity_manager_changes_batch_entry_key" UNIQUE ("batch_uuid", "log", "entry_uuid")
);

CREATE INDEX "activity_manager_changes_entry_idx" ON "activity_manager_changes" ("log", "entry_uuid", "id");

CREATE TABLE "activity_manager_pins" (
	"uuid" uuid PRIMARY KEY DEFAULT gen_random_uuid(),
	"log" varchar(16) NOT NULL,
	"entry_uuid" uuid NOT NULL,
	"snapshot" jsonb NOT NULL,
	"note" text,
	"actor_uuid" uuid REFERENCES "users"("uuid") ON DELETE SET NULL,
	"actor_name" text NOT NULL,
	"created" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "activity_manager_pins_entry_key" UNIQUE ("log", "entry_uuid")
);

CREATE INDEX "activity_manager_pins_actor_uuid_idx" ON "activity_manager_pins" ("actor_uuid");

CREATE TABLE "activity_manager_rules" (
	"uuid" uuid PRIMARY KEY DEFAULT gen_random_uuid(),
	"name" varchar(100) NOT NULL,
	"enabled" boolean DEFAULT true NOT NULL,
	"log" varchar(16) NOT NULL,
	"event_pattern" varchar(255) NOT NULL,
	"older_than_days" integer NOT NULL CHECK ("older_than_days" >= 1),
	"keep_restorable" boolean DEFAULT false NOT NULL,
	"last_run" timestamp with time zone,
	"last_deleted" bigint DEFAULT 0 NOT NULL,
	"created" timestamp with time zone DEFAULT now() NOT NULL
);
