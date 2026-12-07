CREATE TABLE "users" (
    "id" INTEGER NOT NULL,
    "username" TEXT NOT NULL UNIQUE,
    "age" INTEGER,
    PRIMARY KEY ("id")
);
