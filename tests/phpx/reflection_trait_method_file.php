<?php

namespace Cases;

require_once __DIR__ . '/inc/trait_records.php';

class PlainRecordsUser
{
    use TraitRecords;
}

class OverridingRecordsUser
{
    use TraitRecords;

    public function recordTitle($r)
    {
        return "own:$r";
    }
}

class ReflectionTraitMethodFile
{
    private function overridden($obj)
    {
        return (new \ReflectionMethod($obj, 'recordTitle'))->getFileName() !== (new \ReflectionMethod(TraitRecords::class, 'recordTitle'))->getFileName();
    }

    public function run()
    {
        $traitFile = (new \ReflectionMethod(TraitRecords::class, 'other'))->getFileName();
        return [
            $this->overridden(new PlainRecordsUser()),
            $this->overridden(new OverridingRecordsUser()),
            basename($traitFile),
            basename((new \ReflectionMethod(new PlainRecordsUser(), 'other'))->getFileName()),
        ];
    }
}
