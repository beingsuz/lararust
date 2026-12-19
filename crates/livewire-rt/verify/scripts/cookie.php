<?php
require $argv[1].'/vendor/autoload.php';
$app = require $argv[1].'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
echo Illuminate\Support\Facades\Crypt::encrypt(Illuminate\Cookie\CookieValuePrefix::create($argv[2], Illuminate\Support\Facades\Crypt::getKey()).$argv[3], false);
