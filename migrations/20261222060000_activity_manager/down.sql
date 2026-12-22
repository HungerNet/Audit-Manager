DROP TABLE "activity_manager_rules";
DROP TABLE "activity_manager_pins";
DROP TABLE "activity_manager_changes";
DROP TABLE "activity_manager_batches";

ALTER TABLE "admin_activities" DROP COLUMN "activity_manager_uuid";
ALTER TABLE "server_activities" DROP COLUMN "activity_manager_uuid";
ALTER TABLE IF EXISTS "team_activities" DROP COLUMN IF EXISTS "activity_manager_uuid";
ALTER TABLE "user_activities" DROP COLUMN "activity_manager_uuid";
