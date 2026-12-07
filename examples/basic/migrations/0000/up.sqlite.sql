CREATE TABLE "users" (
    "id" INTEGER NOT NULL,
    "username" TEXT NOT NULL UNIQUE,
    "age" INTEGER,
    PRIMARY KEY ("id")
);

CREATE TABLE "posts" (
    "id" INTEGER NOT NULL,
    "title" TEXT NOT NULL,
    "visibility" TEXT CHECK ("visibility" IN ('public', 'private')) NOT NULL,
    "author" INTEGER NOT NULL REFERENCES "users" ("id") ON DELETE CASCADE,
    PRIMARY KEY ("id")
);

CREATE TABLE "posts_likes" (
    "post_id" INTEGER NOT NULL REFERENCES "posts" ("id") ON DELETE CASCADE,
    "like_id" INTEGER NOT NULL REFERENCES "users" ("id") ON DELETE CASCADE,
    PRIMARY KEY ("post_id", "like_id")
);
