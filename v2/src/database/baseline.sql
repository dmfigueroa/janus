CREATE TABLE `watchlists` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`name` text NOT NULL,
	`description` text,
	`created_at` text DEFAULT (CURRENT_TIMESTAMP) NOT NULL,
	`updated_at` text,
	`last_watched_at` text,
	`last_item_added_at` text,
	`item_order_mode` text DEFAULT 'release' NOT NULL,
	`paused_at` text
);
CREATE TABLE `watchlist_items` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`watchlist_id` integer NOT NULL,
	`tmdb_id` text NOT NULL,
	`source` text DEFAULT 'tmdb' NOT NULL,
	`media_type` text NOT NULL,
	`title` text NOT NULL,
	`parent_id` text,
	`parent_title` text,
	`season` integer,
	`episode` text,
	`poster_path` text,
	`release_date` text,
	`vote_average` real,
	`runtime` integer,
	`custom_rank` integer,
	`is_watched` integer DEFAULT false NOT NULL,
	`authors` text,
	`added_at` text DEFAULT (CURRENT_TIMESTAMP) NOT NULL,
	FOREIGN KEY (`watchlist_id`) REFERENCES `watchlists`(`id`) ON UPDATE no action ON DELETE cascade
);
CREATE TABLE `lineups` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`kind` text NOT NULL,
	`system_key` text,
	`name` text NOT NULL,
	`enabled` integer DEFAULT true NOT NULL,
	`rank` integer NOT NULL
);
CREATE TABLE `lineup_watchlists` (
	`lineup_id` integer NOT NULL,
	`watchlist_id` integer NOT NULL,
	FOREIGN KEY (`lineup_id`) REFERENCES `lineups`(`id`) ON UPDATE no action ON DELETE cascade,
	FOREIGN KEY (`watchlist_id`) REFERENCES `watchlists`(`id`) ON UPDATE no action ON DELETE cascade
);
CREATE UNIQUE INDEX `unique_watchlist_item` ON `watchlist_items` (`watchlist_id`,`tmdb_id`,`media_type`);
CREATE INDEX `by_watchlist_release_date` ON `watchlist_items` (`watchlist_id`,`release_date`);
CREATE INDEX `by_watchlist_custom_rank` ON `watchlist_items` (`watchlist_id`,`custom_rank`);
CREATE UNIQUE INDEX `lineups_system_key_unique` ON `lineups` (`system_key`);
CREATE UNIQUE INDEX `unique_lineup_watchlist` ON `lineup_watchlists` (`lineup_id`,`watchlist_id`);
