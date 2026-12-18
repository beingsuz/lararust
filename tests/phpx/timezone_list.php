<?php

namespace Cases;

class TimezoneList
{
    public function run()
    {
        $all = timezone_identifiers_list();
        return [count($all), md5(implode(',', $all)), count(\DateTimeZone::listIdentifiers(\DateTimeZone::EUROPE)), \DateTimeZone::listIdentifiers(\DateTimeZone::UTC)];
    }
}
