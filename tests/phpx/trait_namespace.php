<?php

namespace Cases;

use Cases\Support\TellsTime;

require_once __DIR__ . '/inc/trait_ns.php';

class Clock
{
    public static function now()
    {
        return 'cases-clock';
    }
}

class TraitNamespace
{
    use TellsTime;

    public function run()
    {
        return [$this->currentTime(), Clock::now()];
    }
}
