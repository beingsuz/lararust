FROM php:8.4-cli
RUN apt-get update && apt-get install -y --no-install-recommends git unzip libicu-dev libzip-dev libpng-dev libsqlite3-dev libgmp-dev \
 && docker-php-ext-install intl bcmath gd zip pdo_mysql pdo_sqlite gmp pcntl \
 && rm -rf /var/lib/apt/lists/*
COPY --from=composer:2 /usr/bin/composer /usr/bin/composer
