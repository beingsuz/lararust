<?php

namespace Cases\Support;

class Clock
{
    public static function now()
    {
        return 'support-clock';
    }
}

trait TellsTime
{
    public function currentTime()
    {
        return [Clock::now(), new Clock() instanceof Clock, Clock::class];
    }
}
