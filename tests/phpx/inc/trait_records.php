<?php

namespace Cases;

trait TraitRecords
{
    public function recordTitle($r)
    {
        return "t:$r";
    }

    public function other()
    {
        return 'o';
    }
}
