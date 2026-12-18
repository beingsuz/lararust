<?php

namespace Cases;

class StaticCoalesceInclude
{
    private static function loadFile(string $file): array|false
    {
        static $files = [];

        return $files[$file] ??= (file_exists($file) ? (include $file) : false);
    }

    public function run()
    {
        $a = self::loadFile(__DIR__ . '/inc/lang_en.php');
        $b = self::loadFile(__DIR__ . '/inc/lang_en.php');
        $c = self::loadFile(__DIR__ . '/inc/missing.php');
        return [$a['months'], ($b['fn'])(4), $c];
    }
}
